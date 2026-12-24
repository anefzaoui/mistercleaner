//! Options: the settings pages.

use egui::{Id, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_language::{fill, mark, t, tc};

use super::heading;
use crate::languages;
use crate::nav::Page;
use crate::prefs::Kept;
use crate::text::{self, UI, UI_BOLD};
use crate::theme::{self, Choice};
use crate::widgets::fill_px;

/// The page's left margin, and as much on the right.
const MARGIN: f32 = 16.0;
/// A line of text under a control.
const LINE: f32 = 18.0;
/// The least a button of a row is wide, its height, and the space beside its text.
const CELL_W: f32 = 110.0;
const CELL_H: f32 = 26.0;
const CELL_PAD: f32 = 8.0;

/// Draws the page, with the theme in use; the one just picked, if any. A language picked is left
/// in `language`.
pub fn options_page(
    ui: &mut Ui,
    r: Rect,
    pg: Page,
    theme: Choice,
    kept: Kept,
    language: &mut languages::State,
) -> Option<Choice> {
    heading(
        ui,
        r,
        tc("options", pg.label),
        // For translators: on a page of Options that isn't built yet
        t("Placeholder: these settings come with the features they change."),
    );
    if pg.id == "settings" {
        let (picked, below) = theme_picker(ui, r, theme, kept);
        language_picker(ui, r, below + LINE, kept, language);
        return picked;
    }
    None
}

/// "Theme": Follow Windows, Light or Dark. It applies at once (app.rs reads the choice every
/// frame) and is kept for the next start (prefs.rs); when it can't be, a line under it says so.
/// The one just picked, the one in use included: a theme this run was only started with is kept
/// once it is picked. And where what it draws ends.
fn theme_picker(ui: &mut Ui, r: Rect, choice: Choice, kept: Kept) -> (Option<Choice>, f32) {
    let choices = Choice::ALL.map(|c| (c, theme_id(c), t(c.label())));
    let setting = Setting {
        // For translators: the window's colours, light or dark
        title: t("Theme"),
        // For translators: a theme's button, read aloud; {name} is the theme's name
        spoken: t("Theme: {name}"),
        hint: t("Follow Windows uses the app mode set in Windows' Personalization settings."),
        kept,
    };
    setting.show(ui, r, r.min.y + 72.0, &choices, choice)
}

/// "Language": Follow Windows, or one of the languages offered, each by its own name. Not shown
/// while there is only English to choose.
fn language_picker(ui: &mut Ui, r: Rect, top: f32, kept: Kept, language: &mut languages::State) {
    let offered = languages::choices();
    if offered.len() < 2 {
        return;
    }
    let follow = (languages::FOLLOW, t("Follow Windows"));
    let names = offered.iter().map(|c| (c.code, c.name));
    let choices: Vec<_> = std::iter::once(follow)
        .chain(names)
        .map(|(code, name)| (code, language_id(code), name))
        .collect();
    let setting = Setting {
        title: t("Language"),
        // For translators: a language's button, read aloud; {name} is the language's name
        spoken: t("Language: {name}"),
        hint: t("Follow Windows uses the first of Windows' display languages that is here."),
        kept,
    };
    let chosen = choices.iter().find(|c| c.0 == language.chosen);
    let chosen = chosen.map_or(languages::FOLLOW, |c| c.0);
    if let (Some(code), _) = setting.show(ui, r, top, &choices, chosen) {
        language.chosen = code.to_owned();
        language.picked = Some(code.to_owned());
    }
}

/// A setting with a few choices, one of them on.
struct Setting {
    title: &'static str,
    /// A choice's name for screen readers, with `{name}`.
    spoken: &'static str,
    hint: &'static str,
    kept: Kept,
}

impl Setting {
    /// Draws it at `top` of the page `r`: joined buttons, the picked one blue, in as many rows as
    /// they need. The one just picked, if any, and where what it draws ends.
    fn show<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        r: Rect,
        top: f32,
        choices: &[(T, Id, &str)],
        mut chosen: T,
    ) -> (Option<T>, f32) {
        let mut picked = None;
        let t = theme::get();
        let left = r.min.x + MARGIN;
        let room = r.width() - 2.0 * MARGIN;
        text::draw(
            ui,
            pos2(left, top),
            self.title,
            UI_BOLD,
            t.text,
            t.content_bg,
        );
        // Every button as wide as the longest name in bold needs.
        let names = choices.iter().map(|c| text::width(ui, c.2, UI_BOLD));
        let w = names.fold(0.0, f32::max) + 2.0 * CELL_PAD;
        let w = w.ceil().max(CELL_W);
        let across = (((room - 1.0) / (w - 1.0)) as usize).max(1);
        for (i, (c, id, name)) in choices.iter().enumerate() {
            // Joined: each button's left border is the previous one's right border.
            let (row, column) = ((i / across) as f32, (i % across) as f32);
            let at = pos2(left + (w - 1.0) * column, top + 20.0 + (CELL_H - 1.0) * row);
            let cell = Rect::from_min_size(at, vec2(w, CELL_H));
            let resp = ui.interact(cell, *id, Sense::click());
            if resp.clicked() {
                chosen = *c;
                picked = Some(*c);
            }
            let on = chosen == *c;
            resp.widget_info(|| {
                let name = fill(self.spoken, &[("name", *name)]);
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
                name,
                if on { UI_BOLD } else { UI },
                fg,
                bg,
            );
            if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
                crate::list::focus_mark(ui, cell.shrink(2.0), fg);
            }
        }
        let rows = choices.len().div_ceil(across) as f32;
        let mut at = pos2(left, top + 31.0 + (CELL_H - 1.0) * rows);
        lines(ui, &mut at, room, self.hint, t.text_dim);
        let why = match self.kept {
            Kept::Yes => None,
            Kept::No => Some(NOT_KEPT),
            Kept::NotYet => Some(NOT_YET),
        };
        if let Some(why) = why {
            lines(ui, &mut at, room, mcl_language::t(why), t.text);
        }
        (picked, at.y)
    }
}

/// Draws `s` from `at` in lines no wider than `room`, and moves `at` below them.
fn lines(ui: &Ui, at: &mut Pos2, room: f32, s: &str, colour: egui::Color32) {
    let width = |s: &str| text::width(ui, s, UI);
    for line in crate::notice::wrap(s, room, usize::MAX, width) {
        text::draw(ui, *at, &line, UI, colour, theme::get().content_bg);
        at.y += LINE;
    }
}

/// Under a control whose choice can't be kept in this run, and while the last save failed.
pub const NOT_KEPT: &str = mark("Not saved: this choice is lost when Mister Cleaner closes.");
pub const NOT_YET: &str = mark("Not saved yet: Mister Cleaner tries again when it closes.");

/// A theme button's own id (its keyboard focus is kept by it).
pub fn theme_id(c: Choice) -> Id {
    Id::unique(("mcl-theme", c.id()))
}

/// A language button's own id.
pub fn language_id(code: &str) -> Id {
    Id::unique(("mcl-language", code))
}
