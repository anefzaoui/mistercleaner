use std::path::Path;

use image::{Rgba, RgbaImage};

use super::super::tests::root;
use super::*;
use crate::theme;

const WHITE: [u8; 3] = [255; 3];
const BLACK: [u8; 3] = [0; 3];
const BLUE: [u8; 3] = [0, 99, 177];
const ACCENT: [u8; 3] = [16, 124, 16];

fn accent() -> Option<[u8; 3]> {
    Some(ACCENT)
}

/// An app's folder: a manifest naming the colour of its tile, and the pictures beside it.
struct App(tempfile::TempDir);

impl App {
    fn new(tile: &str) -> App {
        let app = App(tempfile::tempdir().unwrap());
        std::fs::write(
            app.0.path().join("AppxManifest.xml"),
            format!(
                r#"<Package><Applications><Application Id="App"><uap:VisualElements
                DisplayName="Made up" BackgroundColor="{tile}" Square44x44Logo="Assets\L.png">
                <uap:SplashScreen BackgroundColor="red" Image="Assets\S.png"/>
                </uap:VisualElements></Application></Applications></Package>"#
            ),
        )
        .unwrap();
        std::fs::create_dir(app.0.path().join("Assets")).unwrap();
        app
    }

    /// Adds the picture `L.<name>.png`, 32 x 32: a square of `colour` over its middle half,
    /// nothing around it.
    fn glyph(self, name: &str, colour: [u8; 3]) -> App {
        self.picture(name, |x, y| {
            let on = (8..24).contains(&x) && (8..24).contains(&y);
            let [r, g, b] = colour;
            Rgba(if on { [r, g, b, 255] } else { [0; 4] })
        })
    }

    fn picture(self, name: &str, pixel: impl Fn(u32, u32) -> Rgba<u8>) -> App {
        RgbaImage::from_fn(32, 32, pixel)
            .save(self.assets().join(format!("L.{name}.png")))
            .unwrap();
        self
    }

    fn assets(&self) -> std::path::PathBuf {
        Path::join(self.0.path(), "Assets")
    }

    fn shown(&self, dark: bool) -> Pixels {
        self.with_accent(dark, accent)
    }

    fn with_accent(&self, dark: bool, accent: fn() -> Option<[u8; 3]>) -> Pixels {
        picture(&root(self.0.path()), 32, dark, accent).unwrap()
    }
}

const UNPLATED: &str = "targetsize-32_altform-unplated";
const LIGHT_UNPLATED: &str = "targetsize-32_altform-lightunplated";
const PLATED: &str = "targetsize-32";

fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * p.w + x) * 4) as usize;
    p.rgba[i..i + 4].try_into().unwrap()
}

/// The colour in the corner (the plate, when there is one) and in the middle (the glyph).
fn corner_and_middle(p: &Pixels) -> ([u8; 4], [u8; 4]) {
    assert_eq!((p.w, p.h), (32, 32));
    (at(p, 0, 0), at(p, 16, 16))
}

fn solid([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

const NOTHING: [u8; 4] = [0; 4];

#[test]
fn a_white_glyph_stands_on_its_tiles_colour_in_the_light_look() {
    let app = App::new("#0063B1").glyph(UNPLATED, WHITE);
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (solid(BLUE), solid(WHITE)));
    // On a dark row it can be seen as it is.
    let shown = corner_and_middle(&app.shown(true));
    assert_eq!(shown, (NOTHING, solid(WHITE)));
}

#[test]
fn a_tile_colour_can_be_a_name() {
    for (name, colour) in [("black", BLACK), ("darkSlateBlue", [72, 61, 139])] {
        let app = App::new(name).glyph(UNPLATED, WHITE);
        let shown = corner_and_middle(&app.shown(false));
        assert_eq!(shown, (solid(colour), solid(WHITE)), "{name}");
    }
}

#[test]
fn a_white_glyph_of_a_transparent_tile_stands_on_the_accent_colour() {
    // A colour that isn't one counts as none.
    for tile in ["transparent", "Transparent", "", "#12", "no colour"] {
        let app = App::new(tile).glyph(UNPLATED, WHITE);
        let shown = corner_and_middle(&app.shown(false));
        assert_eq!(shown, (solid(ACCENT), solid(WHITE)), "{tile:?}");
    }
}

#[test]
fn a_plate_never_has_its_glyphs_own_colour() {
    // A white glyph on a white tile: the accent colour instead.
    let app = App::new("#FFFFFF").glyph(UNPLATED, WHITE);
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (solid(ACCENT), solid(WHITE)));
    // An accent colour as pale, or none to be had: Mister Cleaner's blue.
    let ours = theme::LIGHT.accent;
    for accent in [(|| Some([250, 250, 250])) as fn() -> _, || None] {
        let shown = corner_and_middle(&app.with_accent(false, accent));
        assert_eq!(shown, (ours.to_array(), solid(WHITE)));
    }
}

#[test]
fn the_picture_made_for_light_places_comes_first_in_the_light_look() {
    let app = App::new("#0063B1")
        .glyph(PLATED, WHITE)
        .glyph(UNPLATED, WHITE)
        .glyph(LIGHT_UNPLATED, BLACK);
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (NOTHING, solid(BLACK)));
    // And never in the dark look, where the other one is there.
    let shown = corner_and_middle(&app.shown(true));
    assert_eq!(shown, (NOTHING, solid(WHITE)));
}

#[test]
fn a_plate_carries_the_picture_made_for_one() {
    // The plain file is the tile's: its glyph is smaller, with room around it.
    let app = App::new("#0063B1")
        .glyph(PLATED, WHITE)
        .picture(UNPLATED, |_, _| Rgba([255; 4]));
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (solid(BLUE), solid(WHITE)));
    // An empty one is no picture: the glyph it has stays.
    let app = App::new("#0063B1")
        .picture(PLATED, |_, _| Rgba([0; 4]))
        .glyph(UNPLATED, WHITE);
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (solid(BLUE), solid(WHITE)));
}

#[test]
fn a_full_colour_icon_stays_exactly_as_it_is() {
    // White for the most part, with a coloured edge: an envelope, a calendar's page.
    let paint = |x: u32, y: u32| match (x, y) {
        (0..4, _) | (_, 0..4) => Rgba([0; 4]),
        (4..6, _) => Rgba([0, 120, 215, 255]),
        _ => Rgba([255, 255, 255, 255]),
    };
    let app = App::new("#0063B1")
        .glyph(PLATED, WHITE)
        .picture(UNPLATED, paint);
    let file = png_file(
        &root(app.0.path()),
        &app.assets().join(format!("L.{UNPLATED}.png")),
    );
    for dark in [false, true] {
        assert_eq!(Some(app.shown(dark)), file, "dark {dark}");
    }
    // Pale or dark, a colour is a colour.
    for colour in [[255, 250, 180], [0, 10, 70]] {
        let app = App::new("#0063B1").glyph(UNPLATED, colour);
        for dark in [false, true] {
            let shown = corner_and_middle(&app.shown(dark));
            assert_eq!(shown, (NOTHING, solid(colour)), "dark {dark}");
        }
    }
}

#[test]
fn a_black_glyph_does_not_vanish_in_the_dark_look() {
    let app = App::new("#FFB900").glyph(UNPLATED, BLACK);
    let shown = corner_and_middle(&app.shown(true));
    assert_eq!(shown, (solid([255, 185, 0]), solid(BLACK)));
    let shown = corner_and_middle(&app.shown(false));
    assert_eq!(shown, (NOTHING, solid(BLACK)));
    // Only a picture for light places, and a tile as black as the glyph.
    let app = App::new("black").glyph(LIGHT_UNPLATED, BLACK);
    let shown = corner_and_middle(&app.shown(true));
    assert_eq!(shown, (solid(ACCENT), solid(BLACK)));
}

#[test]
fn a_nearly_white_glyph_counts_as_white() {
    // A soft edge, a light grey, and the few dark pixels a drawing tool leaves.
    let app = App::new("#0063B1").picture(UNPLATED, |x, y| match (x, y) {
        (8, 8) => Rgba([90, 90, 90, 255]),
        (8..24, 8..24) => Rgba([232, 232, 232, 255]),
        (7..25, 7..25) => Rgba([255, 255, 255, 90]),
        _ => Rgba([0; 4]),
    });
    let p = app.shown(false);
    assert_eq!(at(&p, 0, 0), solid(BLUE));
    // The soft edge lies over the plate, and lets nothing through.
    let [r, g, b, a] = at(&p, 7, 16);
    assert!(r > 80 && g > 140 && b > 190 && a == 255, "{r} {g} {b} {a}");
}
