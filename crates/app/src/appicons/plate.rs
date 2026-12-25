//! A packaged app's picture for the look it is shown in, and the plate under it where it needs
//! one.
//!
//! An app's `altform-unplated` picture is made for Windows' dark taskbar: often a white glyph,
//! which can't be seen on a light row. Windows takes `altform-lightunplated` in light places, and
//! puts an app without one on a plate, so that it can be seen
//! (<https://learn.microsoft.com/windows/apps/design/iconography/app-icon-construction>). The
//! plate's colour is the tile's, the manifest's `BackgroundColor`; for a "transparent" tile, the
//! user's accent colour.

use egui::Color32;

use super::{On, Pixels, Root, attribute, fit, manifest_logo, package_asset, png_file};
use crate::theme;

type Rgb = [u8; 3];

/// The list picture of the packaged app installed in `root`, `px` x `px`, for the dark look or
/// the light one. `accent` gives the user's accent colour, asked only when a plate needs it.
pub fn picture(root: &Root, px: u32, dark: bool, accent: fn() -> Option<Rgb>) -> Option<Pixels> {
    let xml = root.manifest(&root.dir().join("AppxManifest.xml"))?;
    let logo = manifest_logo(&xml)?;
    let read = |on| png_file(root, &package_asset(root, &logo, px, on)?);
    let own = read(if dark { On::Dark } else { On::Light })?;
    if !vanishes(&own, dark) {
        return Some(fit(own, px));
    }
    // The picture made for a plate leaves room around its glyph.
    let own = read(On::Plate).filter(drawn).unwrap_or(own);
    if !vanishes(&own, dark) {
        return Some(fit(own, px));
    }
    let tile = attribute(&xml, "BackgroundColor").and_then(colour);
    Some(on_plate(fit(own, px), plate(tile, accent, dark)))
}

/// Whether anything of `p` can be seen on some ground.
fn drawn(p: &Pixels) -> bool {
    p.rgba.iter().skip(3).step_by(4).any(|&a| a > 0)
}

/// The least contrast two colours need to be told apart. Low on purpose: Windows' own accent
/// colours carry white glyphs from 1.7 up.
const TOLD_APART: f32 = 1.5;

/// How bright a colour is, as the contrast rule of WCAG counts it.
fn luminance(c: Rgb) -> f32 {
    let [r, g, b] = c.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn told_apart(a: Rgb, b: Rgb) -> bool {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05) >= TOLD_APART
}

fn rgb(c: Color32) -> Rgb {
    [c.r(), c.g(), c.b()]
}

/// Whether `p` can't be seen on the lists of this look: (nearly) all of it is white in the light
/// look, or black in the dark one. A coloured picture never counts, however pale or dark.
fn vanishes(p: &Pixels, dark: bool) -> bool {
    let look = if dark { &theme::DARK } else { &theme::LIGHT };
    let ground = rgb(look.content_bg);
    let (mut all, mut lost) = (0u64, 0u64);
    for px in p.rgba.as_chunks::<4>().0 {
        let (c, a) = ([px[0], px[1], px[2]], u64::from(px[3]));
        if a == 0 {
            continue;
        }
        all += a;
        let grey = c[0].abs_diff(c[1]).max(c[1].abs_diff(c[2])) <= 16;
        if grey && !told_apart(c, ground) {
            lost += a;
        }
    }
    // The rest: the few pixels a drawing tool leaves at an edge.
    all > 0 && lost * 100 >= all * 98
}

/// The plate's colour: the tile's, else the user's accent colour, else Mister Cleaner's blue;
/// never one that the glyph can't be seen on.
fn plate(tile: Option<Rgb>, accent: fn() -> Option<Rgb>, dark: bool) -> Rgb {
    let glyph = if dark { [0; 3] } else { [255; 3] };
    let good = |c: &Rgb| told_apart(*c, glyph);
    tile.filter(good)
        .or_else(|| accent().filter(good))
        .unwrap_or(rgb(theme::LIGHT.accent))
}

/// `p` over a square of `colour`.
fn on_plate(mut p: Pixels, colour: Rgb) -> Pixels {
    for px in p.rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        for (c, under) in px.iter_mut().zip(colour) {
            *c = ((u32::from(*c) * a + u32::from(under) * (255 - a) + 127) / 255) as u8;
        }
        px[3] = 255;
    }
    p
}

/// A manifest's colour: `#RRGGBB` or one of the names it may use; None for "transparent" and for
/// anything else.
fn colour(s: &str) -> Option<Rgb> {
    let s = s.trim();
    let v = match s.strip_prefix('#') {
        Some(hex) if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            u32::from_str_radix(hex, 16).ok()?
        }
        Some(_) => return None,
        None => NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(s))?.1,
    };
    let [_, r, g, b] = v.to_be_bytes();
    Some([r, g, b])
}

/// The colour names a manifest may use
/// (<https://learn.microsoft.com/uwp/schemas/appxpackage/uapmanifestschema/element-uap-visualelements>),
/// with the values CSS gives them (<https://www.w3.org/TR/css-color-4/#named-colors>).
#[rustfmt::skip]
const NAMES: [(&str, u32); 140] = [
    ("aliceblue", 0xF0F8FF), ("antiquewhite", 0xFAEBD7), ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4), ("azure", 0xF0FFFF), ("beige", 0xF5F5DC), ("bisque", 0xFFE4C4),
    ("black", 0x000000), ("blanchedalmond", 0xFFEBCD), ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2), ("brown", 0xA52A2A), ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0), ("chartreuse", 0x7FFF00), ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50), ("cornflowerblue", 0x6495ED), ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C), ("cyan", 0x00FFFF), ("darkblue", 0x00008B), ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B), ("darkgray", 0xA9A9A9), ("darkgreen", 0x006400),
    ("darkkhaki", 0xBDB76B), ("darkmagenta", 0x8B008B), ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00), ("darkorchid", 0x9932CC), ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A), ("darkseagreen", 0x8FBC8F), ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F), ("darkturquoise", 0x00CED1), ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493), ("deepskyblue", 0x00BFFF), ("dimgray", 0x696969),
    ("dodgerblue", 0x1E90FF), ("firebrick", 0xB22222), ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22), ("fuchsia", 0xFF00FF), ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF), ("gold", 0xFFD700), ("goldenrod", 0xDAA520), ("gray", 0x808080),
    ("green", 0x008000), ("greenyellow", 0xADFF2F), ("honeydew", 0xF0FFF0), ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C), ("indigo", 0x4B0082), ("ivory", 0xFFFFF0), ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA), ("lavenderblush", 0xFFF0F5), ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD), ("lightblue", 0xADD8E6), ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF), ("lightgoldenrodyellow", 0xFAFAD2), ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90), ("lightpink", 0xFFB6C1), ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA), ("lightskyblue", 0x87CEFA), ("lightslategray", 0x778899),
    ("lightsteelblue", 0xB0C4DE), ("lightyellow", 0xFFFFE0), ("lime", 0x00FF00),
    ("limegreen", 0x32CD32), ("linen", 0xFAF0E6), ("magenta", 0xFF00FF), ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA), ("mediumblue", 0x0000CD), ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB), ("mediumseagreen", 0x3CB371), ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A), ("mediumturquoise", 0x48D1CC), ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970), ("mintcream", 0xF5FFFA), ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5), ("navajowhite", 0xFFDEAD), ("navy", 0x000080), ("oldlace", 0xFDF5E6),
    ("olive", 0x808000), ("olivedrab", 0x6B8E23), ("orange", 0xFFA500), ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6), ("palegoldenrod", 0xEEE8AA), ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE), ("palevioletred", 0xDB7093), ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9), ("peru", 0xCD853F), ("pink", 0xFFC0CB), ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6), ("purple", 0x800080), ("red", 0xFF0000), ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1), ("saddlebrown", 0x8B4513), ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460), ("seagreen", 0x2E8B57), ("seashell", 0xFFF5EE), ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0), ("skyblue", 0x87CEEB), ("slateblue", 0x6A5ACD), ("slategray", 0x708090),
    ("snow", 0xFFFAFA), ("springgreen", 0x00FF7F), ("steelblue", 0x4682B4), ("tan", 0xD2B48C),
    ("teal", 0x008080), ("thistle", 0xD8BFD8), ("tomato", 0xFF6347), ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE), ("wheat", 0xF5DEB3), ("white", 0xFFFFFF), ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00), ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests;
