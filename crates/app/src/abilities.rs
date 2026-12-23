//! What this version can change on a PC, one constant for each act: `false` until the act works for
//! people, all the way.
//!
//! - A page turns its button for an act on only while its constant is true, and the code that starts
//!   the act looks at it too.
//! - The read-me of the test version (`tools/release/README.txt`) says of each act that isn't there
//!   yet that it isn't. `tools/release/pack.py` reads this file, and makes no zip while the two
//!   disagree.
//!
//! The change that makes an act work sets its constant, takes that sentence out of the read-me and
//! says there how to undo it.

/// Custom Clean's Run Cleaner.
pub const CLEAN: bool = false;

/// Registry's "Fix selected Issues...".
pub const FIX_REGISTRY: bool = false;

/// Tools > Startup: Enable, Disable and Delete.
// For the tests, until the page has buttons that can be on.
#[cfg_attr(not(test), expect(dead_code))]
pub const SWITCH_STARTUP: bool = false;

/// Tools > Uninstall: starting a program's own uninstaller.
pub const UNINSTALL: bool = false;

/// Debloat > Apps: removing Store apps.
// No page offers it yet.
#[expect(dead_code)]
pub const REMOVE_APPS: bool = false;

/// Deleting something for good: what a clean kept for an undo, or without keeping it.
// No page offers it yet.
#[expect(dead_code)]
pub const DELETE_FOR_GOOD: bool = false;

#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, RawInput, Rect, Sense, pos2, vec2};

    use super::*;
    use crate::nav::target;
    use crate::pages::{PageState, show};

    /// Where `label` is on the page `id`, and whether something there takes a click.
    fn button(id: &str, label: &str) -> (egui::Pos2, bool) {
        let (section, page) = target(id).unwrap();
        let page = page.map_or(0, |p| {
            section.pages().iter().position(|x| x.id == p).unwrap()
        });
        let (ctx, mut st) = (Context::default(), PageState::default());
        // The content area, as the window gives it to the page.
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
        let mut at = Vec::new();
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1008.0, 751.0))),
                ..Default::default()
            };
            crate::text::take_drawn();
            let mut out = ctx.run_ui(input, |ui| {
                show(ui, area, section, page, &mut st);
            });
            out.textures_delta.clear();
            // Drawn with Windows' own text, or with egui's.
            at = crate::text::take_drawn()
                .into_iter()
                .filter(|d| d.text == label)
                .map(|d| d.pos + vec2(4.0, 4.0))
                .collect();
            at.extend(out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            }));
        }
        // The buttons are in the lower part; a list of pages may have the same word above.
        at.retain(|p| p.y > 600.0);
        let [at] = at[..] else {
            panic!("{id}: one {label:?} below the page: {at:?}");
        };
        let takes = ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, w)| w)
                .any(|w| w.enabled && w.sense.contains(Sense::click()) && w.rect.contains(at))
        });
        (at, takes)
    }

    /// The real pages: an act that isn't there yet has a button that takes no click.
    #[test]
    fn a_page_offers_only_what_this_version_can_do() {
        for (id, label, can) in [
            ("custom", "Run Cleaner", CLEAN),
            ("registry", "Fix selected Issues...", FIX_REGISTRY),
            ("tools/uninstall", "Uninstall", UNINSTALL),
        ] {
            let (at, takes) = button(id, label);
            assert!(can || !takes, "{id}: {label:?} at {at:?} can be clicked");
        }
        // And the test does see a button that is on.
        assert!(button("custom", "Analyze").1);
    }
}
