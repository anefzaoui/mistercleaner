//! Mister Cleaner's icons: our own artwork (issue #38; generated for this project, see
//! ATTRIBUTION.md), shipped as large masters (`assets/icons/ui/`, built by
//! `tools/icon/build_ui_icons.py`) and drawn at the exact pixel size the screen needs.
//!
//! Each icon is resampled from its master once per size (Lanczos on premultiplied alpha, then the
//! same light clean-up the approved 1x picks had) and kept as a texture; a change of the display
//! scale builds new ones. The sidebar glyphs, Health Check's heart and the bulb are white masks,
//! tinted with the theme's colour (theme.rs `Icons`); the 16 px list icons keep their own colours.
//! Those whose dark parts vanish on a dark background have a second master, `<name>-dark.png`
//! (`tools/icon/build_dark_icons.py`), drawn there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use image::{ImageBuffer, Rgba, imageops};

use crate::nav::Section;

/// One icon: its master PNG and whether it is a one-colour mask (tinted when drawn).
pub struct Icon {
    name: &'static str,
    png: &'static [u8],
    /// The master for dark backgrounds, where its own vanishes on them.
    dark: Option<&'static [u8]>,
    mask: bool,
}

impl Icon {
    /// The master drawn on a dark background or a light one.
    fn master(&self, dark: bool) -> &'static [u8] {
        self.dark.filter(|_| dark).unwrap_or(self.png)
    }
}

macro_rules! icon {
    ($set:literal / $name:literal, $mask:expr) => {
        Icon {
            name: concat!($set, "/", $name),
            png: include_bytes!(concat!("../assets/icons/ui/", $set, "/", $name, ".png")),
            dark: None,
            mask: $mask,
        }
    };
    // One with a version for dark backgrounds beside it.
    ($set:literal / $name:literal, $mask:expr, dark) => {
        Icon {
            dark: Some(include_bytes!(concat!(
                "../assets/icons/ui/",
                $set,
                "/",
                $name,
                "-dark.png"
            ))),
            ..icon!($set / $name, $mask)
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
    pub static DEBLOAT: Icon = icon!("sidebar" / "debloat", true);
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

/// The bundled icons by kind of program (appicons.rs `Kind`), drawn in code by
/// `tools/icon/draw_kind_icons.py` (style B-1): only where the system has no icon of the
/// program's own (#87). The browser kind is the list's globe. Placeholders until the kind icons
/// are drawn with the rest of the set (#38).
pub mod kinds {
    use super::Icon;
    pub static BROWSER: &Icon = &super::groups::BROWSER;
    pub static APP: Icon = icon!("kinds" / "app", false);
    pub static GAME: Icon = icon!("kinds" / "game", false);
    pub static ARCHIVE: Icon = icon!("kinds" / "archive", false);
    pub static MEDIA: Icon = icon!("kinds" / "media", false);
    pub static OFFICE: Icon = icon!("kinds" / "office", false);
    pub static DEVELOPER: Icon = icon!("kinds" / "developer", false, dark);
    pub static SYSTEM: Icon = icon!("kinds" / "system", false);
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
        Section::Debloat => &sidebar::DEBLOAT,
        Section::SysInfo => &sidebar::SYSINFO,
        Section::Options => &sidebar::OPTIONS,
    }
}

/// The 16 px icons of Tools', Debloat's, Options' and System Info's sub-pages, each beside its page's id
/// (nav.rs): the pages find their icons by id, never by position.
static SYSINFO: [(&str, Icon); 11] = [
    ("summary", icon!("sysinfo" / "summary", false)),
    ("os", icon!("sysinfo" / "os", false, dark)),
    ("cpu", icon!("sysinfo" / "cpu", false, dark)),
    ("ram", icon!("sysinfo" / "ram", false)),
    ("motherboard", icon!("sysinfo" / "motherboard", false)),
    ("graphics", icon!("sysinfo" / "graphics", false, dark)),
    ("storage", icon!("sysinfo" / "storage", false)),
    ("optical", icon!("sysinfo" / "optical", false)),
    ("audio", icon!("sysinfo" / "audio", false)),
    ("peripherals", icon!("sysinfo" / "peripherals", false)),
    ("network", icon!("sysinfo" / "network", false)),
];

/// Debloat's, drawn in code by `tools/icon/draw_debloat_icons.py`.
static DEBLOAT: [(&str, Icon); 13] = [
    ("apps", icon!("debloat" / "apps", false)),
    ("components", icon!("debloat" / "components", false)),
    ("privacy", icon!("debloat" / "privacy", false)),
    ("ai", icon!("debloat" / "ai", false)),
    ("programs", icon!("debloat" / "programs", false)),
    ("updates", icon!("debloat" / "updates", false)),
    ("performance", icon!("debloat" / "performance", false, dark)),
    ("services", icon!("debloat" / "services", false)),
    ("network", icon!("debloat" / "network", false)),
    ("security", icon!("debloat" / "security", false)),
    ("taskbar", icon!("debloat" / "taskbar", false, dark)),
    ("explorer", icon!("debloat" / "explorer", false)),
    ("desktop", icon!("debloat" / "desktop", false, dark)),
];

static TOOLS: [(&str, Icon); 8] = [
    ("uninstall", icon!("tools" / "uninstall", false)),
    ("updater", icon!("tools" / "updater", false)),
    ("startup", icon!("tools" / "startup", false)),
    ("plugins", icon!("tools" / "plugins", false)),
    ("analyzer", icon!("tools" / "diskanalyzer", false)),
    ("duplicates", icon!("tools" / "duplicates", false)),
    ("restore", icon!("tools" / "restore", false, dark)),
    ("wiper", icon!("tools" / "wiper", false)),
];

static OPTIONS: [(&str, Icon); 11] = [
    ("settings", icon!("options" / "settings", false)),
    ("cookies", icon!("options" / "cookies", false)),
    ("include", icon!("options" / "include", false)),
    ("exclude", icon!("options" / "exclude", false)),
    ("scheduling", icon!("options" / "scheduling", false)),
    ("smart", icon!("options" / "smart", false, dark)),
    ("users", icon!("options" / "users", false)),
    ("updates", icon!("options" / "updates", false)),
    ("advanced", icon!("options" / "advanced", false)),
    ("privacy", icon!("options" / "privacy", false)),
    ("about", icon!("options" / "about", false)),
];

/// The 16 px icon of a section's sub-page, by the page's id.
pub fn page(s: Section, id: &str) -> Option<&'static Icon> {
    let table: &'static [(&str, Icon)] = match s {
        Section::SysInfo => &SYSINFO,
        Section::Tools => &TOOLS,
        Section::Debloat => &DEBLOAT,
        Section::Options => &OPTIONS,
        _ => return None,
    };
    table.iter().find(|(p, _)| *p == id).map(|(_, icon)| icon)
}

/// Draws `icon` over `r` (a square, in points), in `tint` if it is a mask. The icon is made at
/// `r`'s exact size in physical pixels and `r` is snapped to whole pixels, so each pixel of the
/// texture lands on one pixel of the screen.
pub fn draw(ui: &Ui, icon: &'static Icon, r: Rect, tint: Color32) {
    let ctx = ui.ctx();
    let dark = icon.dark.is_some() && crate::theme::get().dark;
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
            .entry((icon.name, dark, px))
            .or_insert_with(|| {
                ctx.load_texture(
                    format!("icon {} {px}", icon.name),
                    resample(icon, dark, px),
                    TextureOptions::LINEAR,
                )
            })
            .clone()
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let tint = if icon.mask { tint } else { Color32::WHITE };
    ui.painter().image(tex.id(), at, uv, tint);
}

/// The textures made so far, by icon, whether it is its dark version, and size in pixels, for one
/// display scale.
#[derive(Clone, Default)]
struct Cache(Arc<Mutex<Textures>>);

#[derive(Default)]
struct Textures {
    ppp: f32,
    textures: HashMap<(&'static str, bool, u32), TextureHandle>,
}

/// An icon's pixels at `px` x `px`, as `draw` makes them on a light background (appicons.rs's bundled kind icons, its
/// dump).
pub fn pixels(icon: &Icon, px: u32) -> egui::ColorImage {
    resample(icon, false, px)
}

/// The icon at `px` x `px` pixels: the master scaled with Lanczos on premultiplied alpha (so edges
/// don't darken), then firmer edges as the approved picks had (alpha under 20 dropped, the rest
/// steepened by 1.25) and, for colour icons, a light unsharp mask (sigma 0.8, 50 %).
fn resample(icon: &Icon, dark: bool, px: u32) -> egui::ColorImage {
    let master = image::load_from_memory(icon.master(dark))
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
    use crate::nav::{
        DEBLOAT as DEBLOAT_PAGES, OPTIONS as OPTION_PAGES, SYSINFO as SYSINFO_PAGES,
        TOOLS as TOOL_PAGES,
    };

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
            &kinds::APP,
            &kinds::GAME,
            &kinds::ARCHIVE,
            &kinds::MEDIA,
            &kinds::OFFICE,
            &kinds::DEVELOPER,
            &kinds::SYSTEM,
        ]);
        v.extend(
            SYSINFO
                .iter()
                .chain(&TOOLS)
                .chain(&DEBLOAT)
                .chain(&OPTIONS)
                .map(|(_, icon)| icon),
        );
        v
    }

    #[test]
    fn every_sub_page_has_its_icon() {
        for (s, pages, table) in [
            (Section::SysInfo, SYSINFO_PAGES, &SYSINFO[..]),
            (Section::Tools, TOOL_PAGES, &TOOLS[..]),
            (Section::Debloat, DEBLOAT_PAGES, &DEBLOAT[..]),
            (Section::Options, OPTION_PAGES, &OPTIONS[..]),
        ] {
            // Each page finds its icon by its own id, wherever nav.rs lists it...
            for p in pages {
                assert!(page(s, p.id).is_some(), "{s:?}: no icon for {}", p.id);
            }
            // ...and each icon is some page's: none for a page that isn't there, none twice.
            for (id, _) in table {
                let n = pages.iter().filter(|p| p.id == *id).count();
                assert_eq!(n, 1, "{s:?}: the icon for {id} matches {n} pages");
            }
            assert_eq!(table.len(), pages.len(), "{s:?}");
        }
        assert!(page(Section::Custom, "settings").is_none());
        assert!(page(Section::Tools, "settings").is_none());
    }

    #[test]
    fn each_page_icon_is_the_drawing_made_for_that_page() {
        // An icon's file is named for its page (Disk Analyzer's is `diskanalyzer`), in its
        // section's own folder: the whole path is compared, since two folders can hold a file
        // of the same name (`groups/advanced` and `options/advanced`).
        for (s, table) in [
            (Section::SysInfo, &SYSINFO[..]),
            (Section::Tools, &TOOLS[..]),
            (Section::Debloat, &DEBLOAT[..]),
            (Section::Options, &OPTIONS[..]),
        ] {
            for (id, icon) in table {
                let file = if *id == "analyzer" {
                    "diskanalyzer"
                } else {
                    id
                };
                assert_eq!(icon.name, format!("{}/{file}", s.id()), "{s:?}'s page {id}");
            }
        }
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

    /// Every coloured icon shows on the dark theme's greys at the size of a list: at least 70 % of
    /// its pixels stand out from the page and from the column at 2:1. One that doesn't gets a dark
    /// version (`tools/icon/build_dark_icons.py`), the same size as its own.
    #[test]
    fn every_coloured_icon_shows_on_the_dark_theme() {
        use crate::theme::{DARK, contrast};
        let shown = |icon: &Icon, dark: bool, bg: Color32| {
            let im = resample(icon, dark, 16);
            let ink = im.pixels.iter().filter(|c| c.a() > 76);
            let (mut all, mut seen) = (0, 0);
            for c in ink {
                all += 1;
                seen += usize::from(contrast(bg.blend(*c), bg) >= 2.0);
            }
            seen as f32 / all as f32
        };
        let mut dark_ones = 0;
        for icon in all().into_iter().filter(|i| !i.mask) {
            for bg in [DARK.left_bg, DARK.content_bg] {
                let part = shown(icon, true, bg);
                assert!(part >= 0.7, "{}: {:.0} % shows", icon.name, part * 100.0);
            }
            if let Some(png) = icon.dark {
                dark_ones += 1;
                let size = |png| image::load_from_memory(png).unwrap().width();
                assert_eq!(size(png), size(icon.png), "{}", icon.name);
                // It is needed: the icon's own master doesn't pass, or only just. 0.75, not 0.7: CPU
                // and Operating System lie at 0.67 to 0.69, and one pixel is worth almost 0.01.
                let own = shown(icon, false, DARK.left_bg);
                assert!(own < 0.75, "{}: {:.0} % shows", icon.name, own * 100.0);
            }
        }
        assert_eq!(dark_ones, 9);
    }

    /// The light theme keeps every icon's own master.
    #[test]
    fn a_light_background_gets_the_icons_own_master() {
        for icon in all() {
            assert!(std::ptr::eq(icon.master(false), icon.png), "{}", icon.name);
        }
    }

    #[test]
    fn each_size_is_made_exactly_with_ink_inside() {
        for icon in all() {
            for px in [16, 20, 24, 32, 40, 48, 64, 96, 192] {
                let im = resample(icon, false, px);
                assert_eq!(im.size, [px as usize, px as usize], "{}", icon.name);
                let ink = im.pixels.iter().filter(|c| c.a() > 0).count();
                assert!(ink > (px * px / 8) as usize, "{} at {px}: {ink}", icon.name);
            }
        }
    }

    #[test]
    fn the_heart_is_made_from_a_larger_master_up_to_300_percent() {
        // 96 px at 100 %: 240 px at 250 %, 288 px at 300 %; none of them stretches the master.
        let master = image::load_from_memory(HERO_HEART.png).unwrap();
        assert!(master.width() >= 288, "{}", master.width());
        for px in [96, 120, 144, 192, 240, 288] {
            let im = resample(&HERO_HEART, false, px);
            assert_eq!(im.size, [px as usize, px as usize]);
            // Still a white mask with firm edges at every size.
            for c in &im.pixels {
                assert_eq!([c.r(), c.g(), c.b()], [c.a(); 3], "at {px}");
            }
            let solid = im.pixels.iter().filter(|c| c.a() == 255).count();
            let edge = im
                .pixels
                .iter()
                .filter(|c| c.a() > 0 && c.a() < 255)
                .count();
            assert!(solid > 3 * edge, "at {px}: {solid} solid, {edge} edge");
        }
    }

    #[test]
    fn a_mask_stays_white_with_firm_edges() {
        let im = resample(&sidebar::HEALTH, false, 32);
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
