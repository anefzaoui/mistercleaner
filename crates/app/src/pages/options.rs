//! Options: the settings pages.

use egui::{Id, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use super::{heading, soon};
use crate::nav::Page;
use crate::prefs::Kept;
use crate::text::{self, UI, UI_BOLD};
use crate::theme::{self, Choice};
use crate::widgets::fill_px;

/// Draws the page, with the theme in use; the one just picked, if any.
pub fn options_page(
    ui: &mut Ui,
    r: Rect,
    pg: Page,
    theme: Choice,
    kept: Kept,
    has_app_mode: bool,
) -> Option<Choice> {
    match pg.id {
        "settings" => {
            heading(
                ui,
                r,
                pg.label,
                "More settings come with the features they change.",
            );
            return theme_picker(ui, r, theme, kept, has_app_mode);
        }
        "about" => {
            heading(ui, r, pg.label, "");
            about(ui, r);
        }
        id => {
            heading(ui, r, pg.label, "");
            soon::under_heading(ui, r, will_hold(id));
        }
    }
    None
}

/// "About": which program this is, whose, under which licence, and where to turn.
fn about(ui: &Ui, r: Rect) {
    let t = theme::get();
    let version = format!("Mister Cleaner {}", crate::app::version_line());
    for (i, words) in [
        version.as_str(),
        "Copyright (c) 2026 Ahmed Nefzaoui",
        "Free software under the GNU General Public License, version 3 or later, with no warranty.",
        "Its source, and the place to report a problem: https://github.com/anefzaoui/mistercleaner",
    ]
    .into_iter()
    .enumerate()
    {
        soon::line(
            ui,
            r.min + vec2(16.0, 44.0 + 20.0 * i as f32),
            words,
            t.text,
        );
    }
}

/// What a page that isn't built yet will hold.
fn will_hold(id: &str) -> &'static [&'static str] {
    match id {
        "cookies" => &["Here you will choose the cookies that cleaning leaves alone."],
        "include" => &["Here you will add files and folders of your own to what is cleaned."],
        "exclude" => &["Here you will choose files and folders that are never cleaned."],
        "scheduling" => &["Here you will choose set times, such as once a week."],
        "smart" => {
            &["Here you will choose when Mister Cleaner tells you there is something to clean."]
        }
        "users" => &["Here you will choose whose accounts on this PC are cleaned."],
        "updates" => &[
            "Here you will choose how Mister Cleaner looks for a newer version.",
            "Today it looks only when you click \"Check for updates\", below.",
        ],
        "advanced" => &["Here you will find finer settings, for people who want them."],
        "privacy" => &[
            "Here you will choose what Mister Cleaner may send.",
            "Today it sends nothing by itself. It asks GitHub for the latest version when you click",
            "\"Check for updates\", and a crash report goes out only if you send it.",
        ],
        _ => &[],
    }
}

/// "Theme": Follow Windows, Light or Dark, three joined buttons; the picked one is blue. It
/// applies at once (app.rs reads the choice every frame) and is kept for the next start
/// (prefs.rs); when it can't be, a line under it says so. The one just picked, the one in use
/// included: a theme this run was only started with is kept once it is picked.
fn theme_picker(
    ui: &mut Ui,
    r: Rect,
    mut choice: Choice,
    kept: Kept,
    has_app_mode: bool,
) -> Option<Choice> {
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
        follow_windows_note(has_app_mode),
        UI,
        t.text_dim,
        t.content_bg,
    );
    let why = match kept {
        Kept::Yes => None,
        Kept::No => Some(NOT_KEPT),
        Kept::NotYet => Some(NOT_YET),
    };
    if let Some(why) = why {
        let at = pos2(r.min.x + 16.0, r.min.y + 146.0);
        text::draw(ui, at, why, UI, t.text, t.content_bg);
    }
    picked
}

/// The line under Theme: what Follow Windows follows where Windows has an app mode (Windows 10
/// and later), and what it looks like where there is none (#369).
pub fn follow_windows_note(has_app_mode: bool) -> &'static str {
    if has_app_mode {
        "Follow Windows uses the app mode set in Windows' Personalization settings."
    } else {
        "This Windows has no app mode, so Follow Windows looks the same as Light."
    }
}

/// Under a control whose choice can't be kept in this run, and while the last save failed.
pub const NOT_KEPT: &str = "Not saved: this choice is lost when Mister Cleaner closes.";
pub const NOT_YET: &str = "Not saved yet: Mister Cleaner tries again when it closes.";

/// A theme button's own id (its keyboard focus is kept by it).
pub fn theme_id(c: Choice) -> Id {
    Id::unique(("mcl-theme", c.id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::OPTIONS;

    #[test]
    fn every_page_is_built_or_says_what_it_will_hold() {
        for p in OPTIONS {
            let built = ["settings", "about"].contains(&p.id);
            assert_eq!(will_hold(p.id).is_empty(), built, "{}", p.id);
        }
    }

    /// Windows 7 and 8 have no app mode: the line under Theme says what Follow Windows looks
    /// like there (#369).
    #[test]
    fn follow_windows_says_what_it_does_where_windows_has_no_app_mode() {
        let with = follow_windows_note(true);
        assert!(with.contains("Personalization"), "{with}");
        let without = follow_windows_note(false);
        assert!(without.contains("no app mode"), "{without}");
        assert!(without.contains("same as Light"), "{without}");
        assert!(!without.contains("Personalization"), "{without}");
    }
}
