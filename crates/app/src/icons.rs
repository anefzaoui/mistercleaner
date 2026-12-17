//! Mister Cleaner's icons: our own artwork (issue #38; generated for this project, see
//! ATTRIBUTION.md), shipped as large masters (`assets/icons/ui/`, built by
//! `tools/icon/build_ui_icons.py`) and drawn at the exact pixel size the screen needs.
//!
//! Each icon is resampled from its master once per size (Lanczos on premultiplied alpha, then the
//! same light clean-up the approved 1x picks had) and kept as a texture; a change of the display
//! scale builds new ones. The sidebar glyphs, Health Check's heart and the bulb are white masks,
//! tinted with the theme's colour (theme.rs `Icons`); the 16 px list icons keep their own colours.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use image::{ImageBuffer, Rgba, imageops};

use crate::nav::Section;

/// One icon: its master PNG and whether it is a one-colour mask (tinted when drawn).
pub struct Icon {
    name: &'static str,
    png: &'static [u8],
    mask: bool,
}

macro_rules! icon {
    ($set:literal / $name:literal, $mask:expr) => {
        Icon {
            name: concat!($set, "/", $name),
            png: include_bytes!(concat!("../assets/icons/ui/", $set, "/", $name, ".png")),
            mask: $mask,
        }
    };
}

/// Sidebar glyphs (style A-1: bold flat white), drawn 32 x 32 at 100 %.
pub mod sidebar {
    use super::Icon;
    pub static HEALTH: Icon = icon!("sidebar" / "health", true);
    pub static CUSTOM: Icon = icon!("sidebar" / "custom", true);
    pub static REGISTRY: Icon = icon!("sidebar" / "registry", true);
    pub static TOOLS: Icon = icon!("sidebar" / "tools", true);
    pub static SYSINFO: Icon = icon!("sidebar" / "sysinfo", true);
    pub static OPTIONS: Icon = icon!("sidebar" / "options", true);
}

/// Custom Clean's and Registry's group icons (style B-1: flat colour), 16 x 16 at 100 %: generic
/// drawings, never a program's logo.
pub mod groups {
    use super::Icon;
    pub static BROWSER: Icon = icon!("groups" / "browser", false);
    pub static EXPLORER: Icon = icon!("groups" / "explorer", false);
    pub static SYSTEM: Icon = icon!("groups" / "system", false);
    pub static ADVANCED: Icon = icon!("groups" / "advanced", false);
    pub static APPLICATIONS: Icon = icon!("groups" / "applications", false);
    pub static INTERNET: Icon = icon!("groups" / "internet", false);
    pub static UTILITIES: Icon = icon!("groups" / "utilities", false);
    pub static WINDOWS: Icon = icon!("groups" / "windows", false);
    pub static REGISTRY: Icon = icon!("groups" / "regcleaner", false);
}

/// Health Check's heart (96 x 96 at 100 %).
pub static HERO_HEART: Icon = icon!("extras" / "hero-heart", true);
/// Custom Clean's empty-state bulb (24 x 24 at 100 %).
pub static BULB: Icon = icon!("extras" / "bulb", true);

/// The sidebar glyph of a section.
pub fn section(s: Section) -> &'static Icon {
    match s {
        Section::Health => &sidebar::HEALTH,
        Section::Custom => &sidebar::CUSTOM,
        Section::Registry => &sidebar::REGISTRY,
        Section::Tools => &sidebar::TOOLS,
        Section::SysInfo => &sidebar::SYSINFO,
        Section::Options => &sidebar::OPTIONS,
    }
}

static SYSINFO: [Icon; 11] = [
    icon!("sysinfo" / "summary", false),
    icon!("sysinfo" / "os", false),
    icon!("sysinfo" / "cpu", false),
    icon!("sysinfo" / "ram", false),
    icon!("sysinfo" / "motherboard", false),
    icon!("sysinfo" / "graphics", false),
    icon!("sysinfo" / "storage", false),
    icon!("sysinfo" / "optical", false),
    icon!("sysinfo" / "audio", false),
    icon!("sysinfo" / "peripherals", false),
    icon!("sysinfo" / "network", false),
];

static TOOLS: [Icon; 8] = [
    icon!("tools" / "uninstall", false),
    icon!("tools" / "updater", false),
    icon!("tools" / "startup", false),
    icon!("tools" / "plugins", false),
    icon!("tools" / "diskanalyzer", false),
    icon!("tools" / "duplicates", false),
    icon!("tools" / "restore", false),
    icon!("tools" / "wiper", false),
];

static OPTIONS: [Icon; 11] = [
    icon!("options" / "settings", false),
    icon!("options" / "cookies", false),
    icon!("options" / "include", false),
    icon!("options" / "exclude", false),
    icon!("options" / "scheduling", false),
    icon!("options" / "smart", false),
    icon!("options" / "users", false),
    icon!("options" / "updates", false),
    icon!("options" / "advanced", false),
    icon!("options" / "privacy", false),
    icon!("options" / "about", false),
];

/// The 16 px icon of a section's sub-page, by its index in `Section::pages()` (the tables
/// above are in the same order as nav.rs's lists).
pub fn page(s: Section, i: usize) -> Option<&'static Icon> {
    match s {
        Section::SysInfo => SYSINFO.get(i),
        Section::Tools => TOOLS.get(i),
        Section::Options => OPTIONS.get(i),
        _ => None,
    }
}

/// Draws `icon` over `r` (a square, in points), in `tint` if it is a mask. The icon is made at
/// `r`'s exact size in physical pixels and `r` is snapped to whole pixels, so each pixel of the
/// texture lands on one pixel of the screen.
pub fn draw(ui: &Ui, icon: &'static Icon, r: Rect, tint: Color32) {
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    let px = (r.width() * ppp).round().max(1.0) as u32;
    let min = pos2((r.min.x * ppp).round(), (r.min.y * ppp).round()) / ppp;
    let at = Rect::from_min_size(min, vec2(px as f32, px as f32) / ppp);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(egui::Id::NULL).clone());
    let tex = {
        let mut c = cache.0.lock().unwrap_or_else(|e| e.into_inner());
        if c.ppp != ppp {
            // A new scale: the textures made for the old one aren't needed any more.
            c.ppp = ppp;
            c.textures.clear();
        }
        c.textures
            .entry((icon.name, px))
            .or_insert_with(|| {
                ctx.load_texture(
                    format!("icon {} {px}", icon.name),
                    resample(icon, px),
                    TextureOptions::LINEAR,
                )
            })
            .clone()
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let tint = if icon.mask { tint } else { Color32::WHITE };
    ui.painter().image(tex.id(), at, uv, tint);
}

/// The textures made so far, by icon and size in pixels, for one display scale.
#[derive(Clone, Default)]
struct Cache(Arc<Mutex<Textures>>);

#[derive(Default)]
struct Textures {
    ppp: f32,
    textures: HashMap<(&'static str, u32), TextureHandle>,
}

/// The icon at `px` x `px` pixels: the master scaled with Lanczos on premultiplied alpha (so edges
/// don't darken), then firmer edges as the approved picks had (alpha under 20 dropped, the rest
/// steepened by 1.25) and, for colour icons, a light unsharp mask (sigma 0.8, 50 %).
fn resample(icon: &Icon, px: u32) -> egui::ColorImage {
    let master = image::load_from_memory(icon.png)
        .expect("every bundled icon is a valid PNG file")
        .to_rgba8();
    let pre: ImageBuffer<Rgba<f32>, Vec<f32>> =
        ImageBuffer::from_fn(master.width(), master.height(), |x, y| {
            let [r, g, b, a] = master.get_pixel(x, y).0.map(|v| v as f32 / 255.0);
            Rgba([r * a, g * a, b * a, a])
        });
    let small = imageops::resize(&pre, px, px, imageops::FilterType::Lanczos3);
    // Straight colour (black where nothing is drawn, as the picks' tools had it).
    let straight: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_fn(px, px, |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        if a > 0.0 {
            Rgba([r / a, g / a, b / a, 1.0])
        } else {
            Rgba([0.0, 0.0, 0.0, 1.0])
        }
    });
    let blurred = (!icon.mask).then(|| imageops::blur(&straight, 0.8));
    let mut rgba = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let a = (small.get_pixel(x, y).0[3] * 255.0).clamp(0.0, 255.0);
            let a = if a < 20.0 {
                0.0
            } else {
                ((a - 20.0) * 1.25).min(255.0)
            };
            let rgb = match &blurred {
                None => [255.0; 3],
                Some(b) => {
                    let (c, b) = (straight.get_pixel(x, y).0, b.get_pixel(x, y).0);
                    [0, 1, 2].map(|i| (c[i] + 0.5 * (c[i] - b[i])) * 255.0)
                }
            };
            rgba.extend(rgb.map(|v| v.round().clamp(0.0, 255.0) as u8));
            rgba.push(a.round() as u8);
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &rgba)
}

/// The size grip in a window's bottom-right corner (`corner` = the client's bottom-right): six
/// dots in a triangle, each a `light` dot with a `dark` one up and left of it.
pub fn size_grip(p: &Painter, corner: Pos2, light: Color32, dark: Color32) {
    for (cx, cy) in [(1, 1), (2, 1), (3, 1), (2, 2), (3, 2), (3, 3)] {
        let x = corner.x - 4.0 * (4 - cx) as f32;
        let y = corner.y - 4.0 * (4 - cy) as f32;
        p.rect_filled(Rect::from_min_size(pos2(x, y), vec2(2.0, 2.0)), 0.0, light);
        p.rect_filled(
            Rect::from_min_size(pos2(x - 1.0, y - 1.0), vec2(2.0, 2.0)),
            0.0,
            dark,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::{OPTIONS as OPTION_PAGES, SYSINFO as SYSINFO_PAGES, TOOLS as TOOL_PAGES};

    fn all() -> Vec<&'static Icon> {
        let mut v: Vec<&'static Icon> = Section::ALL.into_iter().map(section).collect();
        v.extend([
            &groups::BROWSER,
            &groups::EXPLORER,
            &groups::SYSTEM,
            &groups::ADVANCED,
            &groups::APPLICATIONS,
            &groups::INTERNET,
            &groups::UTILITIES,
            &groups::WINDOWS,
            &groups::REGISTRY,
            &HERO_HEART,
            &BULB,
        ]);
        v.extend(SYSINFO.iter().chain(&TOOLS).chain(&OPTIONS));
        v
    }

    #[test]
    fn every_sub_page_has_its_icon() {
        // The tables follow nav.rs's lists one for one.
        for (s, pages) in [
            (Section::SysInfo, SYSINFO_PAGES),
            (Section::Tools, TOOL_PAGES),
            (Section::Options, OPTION_PAGES),
        ] {
            for i in 0..pages.len() {
                assert!(page(s, i).is_some(), "{s:?} page {i}");
            }
            assert!(page(s, pages.len()).is_none());
        }
        assert!(page(Section::Custom, 0).is_none());
    }

    #[test]
    fn masters_are_large_squares_and_masks_are_white() {
        for icon in all() {
            let im = image::load_from_memory(icon.png).unwrap().to_rgba8();
            assert_eq!(im.width(), im.height(), "{}", icon.name);
            // At least four times the 32 px glyph's and eight times a list icon's size, for
            // high-density screens.
            assert!(im.width() >= 128, "{}: {}", icon.name, im.width());
            if icon.mask {
                for p in im.pixels().filter(|p| p.0[3] > 0) {
                    assert_eq!(&p.0[..3], &[255, 255, 255], "{}", icon.name);
                }
            }
        }
    }

    #[test]
    fn each_size_is_made_exactly_with_ink_inside() {
        for icon in all() {
            for px in [16, 20, 24, 32, 40, 48, 64, 96, 192] {
                let im = resample(icon, px);
                assert_eq!(im.size, [px as usize, px as usize], "{}", icon.name);
                let ink = im.pixels.iter().filter(|c| c.a() > 0).count();
                assert!(ink > (px * px / 8) as usize, "{} at {px}: {ink}", icon.name);
            }
        }
    }

    #[test]
    fn a_mask_stays_white_with_firm_edges() {
        let im = resample(&sidebar::HEALTH, 32);
        for c in &im.pixels {
            // Premultiplied white: every channel equals the alpha.
            assert_eq!([c.r(), c.g(), c.b()], [c.a(); 3]);
        }
        let solid = im.pixels.iter().filter(|c| c.a() == 255).count();
        let edge = im
            .pixels
            .iter()
            .filter(|c| c.a() > 0 && c.a() < 255)
            .count();
        assert!(solid > 3 * edge, "{solid} solid, {edge} edge");
    }
}
