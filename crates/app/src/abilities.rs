//! Seven acts that change a PC, a constant for each: whether Mister Cleaner does it for people. All are
//! `false`: nothing in the app starts any of them. (Other pages will change a PC too, such as Browser
//! Plugins and System Restore; their acts aren't here yet.)
//!
//! A page whose button for an act does nothing yet checks at build time that the act's constant is
//! `false`. So a constant can't be set alone, in front of a button that does nothing: the change
//! that makes an act work replaces that check by the button that starts it, and sets the constant.
//! The rule from then on: the code that starts an act asks its constant too, when it runs, and not
//! only the page that draws the button. An act can also be started by a key, a menu or a command.

/// Custom Clean's Run Cleaner.
pub const CLEAN: bool = false;

/// Registry's "Fix selected Issues...".
pub const FIX_REGISTRY: bool = false;

/// Tools > Startup: Enable, Disable and Delete.
pub const SWITCH_STARTUP: bool = false;

/// Tools > Uninstall: starting a program's own uninstaller.
pub const UNINSTALL: bool = false;

/// Removing Store apps (Debloat > Apps). No page has a button for it.
pub const REMOVE_APPS: bool = false;
const _: () = assert!(!REMOVE_APPS, "nothing in the app starts it yet");

/// Deleting something for good, with no way back: Tools > Drive Wiper's "Wipe".
pub const DELETE_FOR_GOOD: bool = false;

/// Mister Cleaner's own update: downloading it, and putting it in the program's place (#17). What
/// starts either asks `selfupdate::may_install`, which wants the release key too. Everything behind
/// it is written; it stays off until a real update has run in a test machine, from one build to the
/// next, with the maintainer's key and setup.
pub const INSTALL_UPDATE: bool = false;

/// Not an act that changes a PC, but one that goes online by itself: looking for a new version as the app
/// starts and once a day. The maintainer agreed to it on 2026-12-24, on by default, from the first
/// signed release on: `false` until that release, and `true` with it, not before. Until then GitHub is
/// asked only when the person clicks "Check for updates".
pub const LOOK_FOR_UPDATES: bool = false;

#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, RawInput, Rect, Sense, pos2, vec2};

    use super::*;
    use crate::nav::target;
    use crate::pages::{PageState, show};

    /// Whether something takes a click where the page `id` draws `label` in its lower part.
    fn takes_a_click(id: &str, label: &str) -> bool {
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
        // The list of a section's pages may have the same word, above.
        at.retain(|p| p.y > 600.0);
        let [at] = at[..] else {
            panic!("{id}: one {label:?} below the page: {at:?}");
        };
        ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, w)| w)
                .any(|w| w.enabled && w.sense.contains(Sense::click()) && w.rect.contains(at))
        })
    }

    /// The real pages: the button for an act that isn't there yet takes no click. (Startup's own
    /// test, `the_buttons_do_nothing`, clicks on its three.)
    #[test]
    fn the_button_of_an_act_that_isnt_there_takes_no_click() {
        for (id, label, there) in [
            ("custom", "Run Cleaner", CLEAN),
            ("registry", "Fix selected Issues...", FIX_REGISTRY),
            ("tools/uninstall", "Uninstall", UNINSTALL),
            ("tools/wiper", "Wipe", DELETE_FOR_GOOD),
        ] {
            assert!(there || !takes_a_click(id, label), "{id}: {label:?}");
        }
        // The test does see a button that is on.
        assert!(takes_a_click("custom", "Analyze"));
    }
}
