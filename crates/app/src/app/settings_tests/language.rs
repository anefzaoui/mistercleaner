//! The window in another language (#45), and the choice of it in Options.

use super::*;
use crate::languages::{self, FOLLOW};
use crate::pages::options::language_id;

/// The made-up language: every text in brackets, about 40 % longer.
const LONGER: &str = "en-xa";

/// The settings in `dir`, as a start reads them.
fn prefs(dir: &Path) -> Prefs {
    let at_once = Timing {
        settle: Duration::ZERO,
        longest: Duration::ZERO,
    };
    Prefs::with(Store::open_timed(dir, at_once))
}

/// What a frame draws through text.rs: each text, and the box it takes.
fn boxes(w: &mut Window) -> Vec<(String, Rect)> {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            vec2(m::CLIENT_W, m::CLIENT_H),
        )),
        ..Default::default()
    };
    text::take_drawn();
    let mut boxes = Vec::new();
    let mut out = w.ctx.run_ui(input, |ui| {
        w.app.window(ui);
        boxes = text::take_drawn()
            .into_iter()
            .map(|d| {
                let size = vec2(text::width(ui, &d.text, d.style), 16.0);
                (d.text, Rect::from_min_size(d.pos, size))
            })
            .collect();
    });
    out.textures_delta.clear();
    boxes
}

/// Every text of Options and the bottom bar goes through the files, and a longer language's stay
/// inside the window, none over another.
#[test]
fn options_and_the_bottom_bar_hold_longer_texts() {
    languages::TRIED.set(Some("all"));
    for pg in crate::nav::OPTIONS {
        mcl_language::with(LONGER, || {
            let dir = tempfile::tempdir().unwrap();
            let at = format!("options/{}", pg.id);
            let mut w = Window::open(dir.path(), (Some(&at), None));
            w.app.state.language.chosen = LONGER.to_owned();
            let page = Rect::from_min_max(
                pos2(m::SIDEBAR_W, m::HEADER_H),
                pos2(m::CLIENT_W, m::CLIENT_H),
            );
            let seen: Vec<_> = boxes(&mut w)
                .into_iter()
                .filter(|(_, r)| page.contains(r.min))
                .collect();
            // The sub-pages' names and the bottom bar's link, at least.
            assert!(seen.len() > crate::nav::OPTIONS.len(), "{at}: {seen:?}");
            for (i, (text, r)) in seen.iter().enumerate() {
                assert!(
                    page.contains_rect(*r),
                    "{at}: {text:?} leaves the window: {r:?}"
                );
                for (other, o) in &seen[..i] {
                    let both = r.intersect(*o);
                    let over = both.width() > 1.0 && both.height() > 2.0;
                    assert!(!over, "{at}: {text:?} over {other:?}");
                }
            }
            let untouched = |s: &str| {
                let name = mcl_language::all_choices().iter().any(|c| c.name == s);
                // A wrapped line has its brackets on other lines, but none is plain English.
                !name && s.chars().any(char::is_alphabetic) && s.is_ascii()
            };
            // The version line is the same in every language.
            let version = w.app.version.clone();
            let plain = seen.iter().filter(|(s, _)| untouched(s) && *s != version);
            let plain: Vec<_> = plain.collect();
            assert!(plain.is_empty(), "{at}: not through the files: {plain:?}");
        });
    }
}

/// While only English can be chosen, Options doesn't ask, and looks as it did.
#[test]
fn one_language_is_no_choice() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), OPTIONS);
    let drawn = w.frame(vec![]);
    let offered = languages::choices().len() > 1;
    assert_eq!(drawn.iter().any(|s| s == "Language"), offered, "{drawn:?}");
    // Its line in one piece, and its buttons as wide as they were.
    let line = "Follow Windows uses the app mode set in Windows' Personalization settings.";
    assert!(drawn.iter().any(|s| s == line), "{drawn:?}");
    for c in Choice::ALL {
        assert_eq!(w.place(theme_id(c)).size(), vec2(110.0, 26.0), "{c:?}");
    }
}

/// A language picked is used at once, kept, and used at the next start.
#[test]
fn a_language_is_used_at_once_and_kept() {
    languages::TRIED.set(Some("all"));
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), OPTIONS);
    assert!(w.drawn().contains("Language"));
    w.click_on(language_id("fr"));
    assert_eq!(mcl_language::code(), "fr");
    let drawn = w.drawn();
    assert!(drawn.contains("Langue"), "{drawn}");
    assert!(!drawn.contains("Check for updates"), "{drawn}");
    w.close();
    assert_eq!(saved(dir.path())["language"], "fr");

    languages::start(&prefs(dir.path()));
    let mut w = Window::open(dir.path(), OPTIONS);
    assert_eq!(w.app.state.language.chosen, "fr");
    // By the keyboard, back to Windows' language: English, in a test.
    w.tab_to_and_press(language_id(FOLLOW), Key::Space);
    assert_eq!(mcl_language::code(), "en");
    assert!(w.drawn().contains("Language"));
    w.close();
    assert_eq!(saved(dir.path())["language"], FOLLOW);
}

/// A saved language nobody has reviewed yet isn't used, and stays in the settings.
#[test]
fn a_language_not_offered_follows_windows() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file(dir.path()), r#"{"version":1,"language":"xx"}"#).unwrap();
    let kept = prefs(dir.path());
    assert_eq!(languages::state(&kept).chosen, FOLLOW);
    languages::start(&kept);
    assert_eq!(mcl_language::code(), "en");
}
