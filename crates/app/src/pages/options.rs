//! Options: the settings pages.

use egui::{Id, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use super::custom::{TICK, px};
use super::heading;
use crate::nav::Page;
use crate::prefs::Kept;
use crate::text::{self, UI, UI_BOLD};
use crate::theme::{self, Choice};
use crate::widgets::fill_px;

/// Draws the page, with the theme in use; the one just picked, if any.
pub fn options_page(ui: &mut Ui, r: Rect, pg: Page, theme: Choice, kept: Kept) -> Option<Choice> {
    heading(
        ui,
        r,
        pg.label,
        "Placeholder: these settings come with the features they change.",
    );
    if pg.id == "settings" {
        return theme_picker(ui, r, theme, kept);
    }
    None
}

/// "Theme": Follow Windows, Light or Dark, three joined buttons; the picked one is blue. It
/// applies at once (app.rs reads the choice every frame) and is kept for the next start
/// (prefs.rs); when it can't be, a line under it says so. The one just picked, the one in use
/// included: a theme this run was only started with is kept once it is picked.
fn theme_picker(ui: &mut Ui, r: Rect, mut choice: Choice, kept: Kept) -> Option<Choice> {
    let mut picked = None;
    let t = theme::get();
    text::draw(
        ui,
        r.min + vec2(16.0, 72.0),
        "Theme",
        UI_BOLD,
        t.text,
        t.content_bg,
    );
    const W: f32 = 110.0;
    const H: f32 = 26.0;
    for (i, c) in Choice::ALL.into_iter().enumerate() {
        // Joined: each button's left border is the previous one's right border.
        let cell = Rect::from_min_size(r.min + vec2(16.0 + (W - 1.0) * i as f32, 92.0), vec2(W, H));
        let resp = ui.interact(cell, theme_id(c), Sense::click());
        if resp.clicked() {
            choice = c;
            picked = Some(c);
        }
        let on = choice == c;
        resp.widget_info(|| {
            let name = format!("Theme: {}", c.label());
            WidgetInfo::selected(accesskit::Role::RadioButton, true, on, name)
        });
        let (bg, fg, border) = if on {
            (t.accent, t.action_text, t.accent)
        } else if resp.hovered() {
            (t.button_hover_bg, t.text, t.button_hover_border)
        } else {
            (t.button_bg, t.text, t.button_border)
        };
        fill_px(ui, cell, border);
        fill_px(ui, cell.shrink(1.0), bg);
        text::draw_centered(
            ui,
            cell.center().x,
            cell.min.y + 7.0,
            c.label(),
            if on { UI_BOLD } else { UI },
            fg,
            bg,
        );
        if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
            crate::list::focus_mark(ui, cell.shrink(2.0), fg);
        }
    }
    text::draw(
        ui,
        pos2(r.min.x + 16.0, r.min.y + 128.0),
        "Follow Windows uses the app mode set in Windows' Personalization settings.",
        UI,
        t.text_dim,
        t.content_bg,
    );
    say_kept(ui, pos2(r.min.x + 16.0, r.min.y + 146.0), kept);
    picked
}

/// The line under a control whose choice isn't kept.
fn say_kept(ui: &Ui, at: egui::Pos2, kept: Kept) {
    let why = match kept {
        Kept::Yes => return,
        Kept::No => NOT_KEPT,
        Kept::NotYet => NOT_YET,
    };
    let t = theme::get();
    text::draw(ui, at, why, UI, t.text, t.content_bg);
}

/// Options > Updates: whether Mister Cleaner looks for a newer version of itself without being asked
/// (#5). It applies at once, and is kept for the next start. The person's new answer, if they gave
/// one. `works`: looking by itself is switched on (abilities.rs); else the box is empty and off, and
/// a line says why.
pub fn updates_page(
    ui: &mut Ui,
    r: Rect,
    pg: Page,
    on: bool,
    kept: Kept,
    works: bool,
) -> Option<bool> {
    heading(
        ui,
        r,
        pg.label,
        "Here you can choose when Mister Cleaner looks for a new version of itself.",
    );
    let t = theme::get();
    let o = r.min + vec2(16.0, 72.0);
    // The box, 13 px, and its words: a click on either switches it.
    let label = "Check for updates when Mister Cleaner starts, and once a day";
    let wide = 19.0 + text::width(ui, label, UI) + 4.0;
    let row = Rect::from_min_size(o - vec2(2.0, 3.0), vec2(wide + 2.0, 19.0));
    let sense = if works {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(row, check_updates_id(), sense);
    let clicked = works && resp.clicked();
    let now = works && on != clicked;
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, works, now, label));
    let square = Rect::from_min_size(o, vec2(13.0, 13.0));
    let (border, ink) = match (works, resp.hovered()) {
        (false, _) => (t.border, t.text_dim),
        (true, false) => (t.box_border, t.text),
        (true, true) => (t.button_hover_border, t.text),
    };
    fill_px(ui, square, border);
    fill_px(ui, square.shrink(1.0), t.box_fill);
    if now {
        for &(dx, dy, len) in TICK {
            px(ui, o.x + 3.0 + dx, o.y + 3.0 + dy, len, 1.0, t.tick);
        }
    }
    text::draw(ui, o + vec2(19.0, 0.0), label, UI, ink, t.content_bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, row, t.text);
    }
    let mut lines = vec![
        "This goes online: it asks GitHub, where Mister Cleaner is published. So GitHub sees your internet",
        "address and which version of Mister Cleaner asks. The list of your programs or files isn't sent.",
        "It only tells you of a new version. Nothing is downloaded or installed by itself.",
        "\"Check for updates\" at the bottom of the window asks GitHub when you click it.",
    ];
    if !works {
        lines.insert(0, ONLY_WHEN_ASKED);
    }
    for (i, line) in lines.iter().enumerate() {
        let at = o + vec2(0.0, 24.0 + 18.0 * i as f32);
        text::draw(ui, at, line, UI, t.text_dim, t.content_bg);
    }
    if works {
        say_kept(ui, o + vec2(0.0, 100.0), kept);
    }
    clicked.then_some(now)
}

/// Why the box is off.
const ONLY_WHEN_ASKED: &str =
    "Not available yet: for now Mister Cleaner looks only when you click \"Check for updates\".";

/// The box's own id (its keyboard focus is kept by it).
pub fn check_updates_id() -> Id {
    Id::unique("mcl-check-updates")
}

/// Under a control whose choice can't be kept in this run, and while the last save failed.
pub const NOT_KEPT: &str = "Not saved: this choice is lost when Mister Cleaner closes.";
pub const NOT_YET: &str = "Not saved yet: Mister Cleaner tries again when it closes.";

/// A theme button's own id (its keyboard focus is kept by it).
pub fn theme_id(c: Choice) -> Id {
    Id::unique(("mcl-theme", c.id()))
}

// The words are drawn by Windows (text.rs).
#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, Event, Key, Modifiers, RawInput};

    use super::*;

    /// The page's answer to Space on the box, and what it draws.
    fn space(on: bool, works: bool) -> (Option<bool>, String) {
        let ctx = Context::default();
        let (section, _) = crate::nav::target("options/updates").unwrap();
        let page = section.pages().iter().find(|p| p.id == "updates").unwrap();
        let mut answer = None;
        let mut drawn = String::new();
        for key in [false, false, true, false] {
            let events = key.then_some(Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
            let input = RawInput {
                screen_rect: Some(area),
                events: events.into_iter().collect(),
                ..Default::default()
            };
            text::take_drawn();
            let mut out = ctx.run_ui(input, |ui| {
                ui.memory_mut(|m| m.request_focus(check_updates_id()));
                let new = updates_page(ui, area, *page, on, Kept::Yes, works);
                answer = new.or(answer);
            });
            out.textures_delta.clear();
            let texts = text::take_drawn().into_iter().map(|d| d.text);
            drawn = texts.collect::<Vec<_>>().join(" ");
        }
        (answer, drawn)
    }

    #[test]
    fn the_box_switches_and_says_what_github_sees() {
        for on in [true, false] {
            let (answer, drawn) = space(on, true);
            assert_eq!(answer, Some(!on));
            assert!(drawn.contains("sees your internet address"), "{drawn}");
            assert!(drawn.contains("which version of Mister Cleaner"), "{drawn}");
            assert!(!drawn.contains("Not available yet"), "{drawn}");
        }
    }

    #[test]
    fn while_looking_by_itself_is_off_the_box_does_nothing_and_says_why() {
        let (answer, drawn) = space(true, false);
        assert_eq!(answer, None);
        assert!(drawn.contains("Not available yet"), "{drawn}");
    }
}
