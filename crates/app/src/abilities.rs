//! Six acts that change a PC, a constant for each: whether Mister Cleaner does it for people. One is
//! open: Tools > Uninstall starts a program's own uninstaller, after a question each time. (Other
//! pages will change a PC too, such as Browser Plugins and System Restore; their acts aren't here
//! yet.)
//!
//! A page whose button for an act does nothing yet checks at build time that the act's constant is
//! `false`. So a constant can't be set alone, in front of a button that does nothing: the change
//! that makes an act work replaces that check by the button that starts it, and sets the constant.
//! The rule from then on: the code that starts an act asks its constant too, when it runs, and not
//! only the page that draws the button. An act can also be started by a key, a menu or a command.

/// Custom Clean's Run Cleaner.
pub const CLEAN: bool = false;

/// Not an act, but how far [`CLEAN`] may go: whether files that belong together (a browser's database
/// with its `-wal`, `-shm` and `-journal`, a LevelDB folder) are proven to go whole and to come back
/// whole: when one of them is in use, after a crash, and at an undo. While it is `false` every plan
/// leaves such a set whole (`cleaning/plan.rs`). Set it in the change that has the proof.
pub const SETS_PROVEN: bool = false;

/// Registry's "Fix selected Issues...".
pub const FIX_REGISTRY: bool = false;

/// Tools > Startup: Enable and Disable. `own_changes/door.rs` asks it each time; a build for tests
/// also does them in a test machine. (Delete isn't there yet, and stays off.)
pub const SWITCH_STARTUP: bool = false;
const _: () = assert!(
    !SWITCH_STARTUP,
    "not proven in the test machines yet: the change that has the proof takes this out"
);

/// Tools > Uninstall: starting a program's own uninstaller. `win32/uninstaller.rs` asks it at each
/// start. No test ever finds it open.
pub const UNINSTALL: bool = true;

/// Removing Store apps (Debloat > Apps). The page and whatever starts a removal both ask it
/// (`pages/debloat/work.rs`); while it is `false`, only a build for trying does it, in a virtual
/// machine.
pub const REMOVE_APPS: bool = false;

/// Deleting something for good, with no way back: Tools > Drive Wiper's "Wipe".
pub const DELETE_FOR_GOOD: bool = false;

/// Not an act either: whether one is there that changes what is the whole computer's. The change engine
/// asks for a restore point before each of those, of a helper run of the program (`--restore-point`),
/// which answers nobody while this is `false`. (Startup's switch and the removal of the account's own
/// Store apps take none: that needs an administrator. Nor does Uninstall: Windows' installer and many
/// others take their own, and we change nothing.)
pub const RESTORE_POINT: bool = CLEAN || FIX_REGISTRY;

#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, Pos2, RawInput, Rect, Sense, pos2, vec2};

    use super::*;
    use crate::nav::target;
    use crate::pages::{PageState, show};

    /// Removing apps is closed for everyone. The change that opens it edits this test, and says
    /// there what the test machines have shown (#30).
    #[test]
    fn removing_apps_is_closed() {
        let open = REMOVE_APPS;
        assert!(!open, "removing apps isn't open yet");
    }

    /// Whether something takes a click where the page `id` draws `label`, right of and below `from`.
    fn takes_a_click(id: &str, label: &str, from: Pos2) -> bool {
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
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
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
        // The list of a section's pages may have the same word, elsewhere.
        at.retain(|p| p.x > from.x && p.y > from.y);
        let [at] = at[..] else {
            panic!("{id}: one {label:?} from {from:?} on: {at:?}");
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
    /// test is `a_closed_page_says_why_and_does_nothing`.)
    #[test]
    fn the_button_of_an_act_that_isnt_there_takes_no_click() {
        let below = pos2(0.0, 600.0);
        let beside = pos2(860.0, 60.0);
        for (id, label, from, there) in [
            ("custom", "Run Cleaner", below, CLEAN),
            ("registry", "Fix selected Issues...", below, FIX_REGISTRY),
            ("tools/uninstall", "Uninstall", beside, UNINSTALL),
            ("tools/wiper", "Wipe", below, DELETE_FOR_GOOD),
        ] {
            assert!(there || !takes_a_click(id, label, from), "{id}: {label:?}");
        }
        // The test does see a button that is on.
        assert!(takes_a_click("custom", "Analyze", below));
    }
}
