use egui::{Context, Event, Key, Modifiers, Pos2, RawInput};

use super::*;

/// The window in `state`, a frame drawn with `key` pressed: what is drawn, and what was asked.
struct Shown {
    ctx: Context,
    updater: Updater,
}

impl Shown {
    fn new(state: &str) -> Shown {
        let mut updater = Updater::default();
        show_state(&mut updater, state);
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut shown = Shown { ctx, updater };
        shown.frame(None);
        shown
    }

    fn frame(&mut self, key: Option<Key>) -> (String, Option<Asked>, Vec<egui::accesskit::Node>) {
        let events = key.map(|key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
            events: events.into_iter().collect(),
            ..Default::default()
        };
        text::take_drawn();
        let mut asked = None;
        let mut out = self.ctx.run_ui(input, |ui| {
            asked = show(ui, &mut self.updater).or(asked.take());
        });
        out.textures_delta.clear();
        let drawn: Vec<String> = text::take_drawn().into_iter().map(|d| d.text).collect();
        let tree = out.platform_output.accesskit_update;
        let nodes = tree.map(|t| t.nodes.into_iter().map(|(_, n)| n).collect());
        (drawn.join(" "), asked, nodes.unwrap_or_default())
    }

    /// Tab to the control named `name`, then Enter on it; what that asked.
    fn enter_on(&mut self, name: &str) -> Option<Asked> {
        for _ in 0..10 {
            self.frame(Some(Key::Tab));
            self.frame(None);
            let focused = self.ctx.memory(|m| m.focused());
            let (_, _, nodes) = self.frame(None);
            let has = nodes.iter().any(|n| {
                n.label() == Some(name) && focused.is_some() && self.is_focused(name, focused)
            });
            if has {
                let (_, asked, _) = self.frame(Some(Key::Enter));
                return asked.or(self.frame(None).1);
            }
        }
        panic!("Tab never reaches {name}");
    }

    fn is_focused(&self, name: &str, focused: Option<Id>) -> bool {
        let window = Id::unique("mcl-update-window");
        let id = match name {
            PAGE_LINK => link_id(),
            "Cancel" => window.with("cancel"),
            _ => window.with("do"),
        };
        focused == Some(id)
    }
}

#[test]
fn each_state_says_what_it_is() {
    for (state, says) in [
        ("offer", ["Mister Cleaner 9.9.9", "Update now"]),
        ("loading", ["Downloading: 12 MB of 29 MB", "Update now"]),
        ("ready", ["downloaded and checked", "Restart and update"]),
        ("starting", ["The setup starts", "Restart and update"]),
        ("closing", ["closes now", "Restart and update"]),
        ("failed", ["damaged or changed", "Try again"]),
        ("off", ["Mister Cleaner 9.9.9", "Update now"]),
    ] {
        let (drawn, _, _) = Shown::new(state).frame(None);
        for words in says
            .iter()
            .chain(&["What is new", "Dark mode follows", PAGE_LINK])
        {
            assert!(drawn.contains(words), "{state}: no {words:?} in {drawn}");
        }
    }
}

/// A copy that can't update itself says why, its button is off and does nothing, and the page can be
/// opened: ours, whatever the server named.
#[test]
fn without_an_update_the_page_is_what_is_left() {
    let mut shown = Shown::new("off");
    let open = shown.updater.open.as_mut().unwrap();
    open.release.page = "https://example.invalid/else".to_owned();
    let why = open.cannot.expect("this build can't update itself");
    let (drawn, _, nodes) = shown.frame(None);
    assert!(drawn.contains(&why[..20]), "{drawn}");
    let button = nodes.iter().find(|n| n.label() == Some("Update now"));
    assert!(button.expect("the button").is_disabled());
    let ctx = shown.ctx.clone();
    assert!(!shown.updater.go_on(&ctx));
    assert!(matches!(
        shown.updater.open.as_ref().unwrap().step,
        Step::Offer
    ));
    let Some(Asked::Page(at)) = shown.enter_on(PAGE_LINK) else {
        panic!("the link opens nothing");
    };
    let ours = "https://github.com/anefzaoui/mistercleaner/releases/tag/v9.9.9";
    assert_eq!(at, ours);
}

#[test]
fn enter_goes_on_only_from_the_button_and_escape_cancels() {
    let mut shown = Shown::new("offer");
    assert!(shown.frame(Some(Key::Enter)).1.is_none());
    assert!(matches!(shown.enter_on("Update now"), Some(Asked::GoOn)));
    let asked = shown.frame(Some(Key::Escape)).1;
    assert!(matches!(asked, Some(Asked::Cancel)));
}

/// Cancel stops a download and goes back to what is new; then it closes the window.
#[test]
fn cancel_stops_a_download_first_and_then_closes() {
    let mut shown = Shown::new("loading");
    let (_, _, nodes) = shown.frame(None);
    let bar = nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("the bar").numeric_value(), Some(42.0));
    shown.updater.cancel();
    assert!(matches!(
        shown.updater.open.as_ref().unwrap().step,
        Step::Offer
    ));
    shown.updater.cancel();
    assert!(shown.updater.open.is_none());
}

#[test]
fn an_address_is_only_made_for_a_version() {
    assert!(page_of("9.9.9").ends_with("/releases/tag/v9.9.9"));
    assert!(page_of("../../x").ends_with("/releases/latest"));
}
