//! The question before apps are removed (#30): what is lost comes first, then each app by its name
//! with what may be lost with it and how it comes back. An app whose loss can't be made good has a
//! box of its own, never ticked beforehand. The box itself is the shared one (pages/dialog.rs).

use egui::accesskit::Role;
use egui::{CursorIcon, Id, Key, Rect, Sense, Ui, pos2, vec2};
use mcl_changes::Back;

use super::removed::store_page;
use super::words;
use super::work::{Asked, family};
use crate::appicons::{self, Known};
use crate::list;
use crate::pages::LIST_ICON;
use crate::pages::custom::lines;
use crate::pages::dialog::{self, Dialog, LINE, Pressed, UNDER};
use crate::pages::table::{BOX, tick_box};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;

pub struct Question {
    apps: Vec<One>,
    scroll: f32,
    /// The page in the Microsoft Store whose link was pressed.
    open: Option<String>,
}

/// One app of the question.
struct One {
    asked: Asked,
    icon: Known,
    /// Its page in the Microsoft Store, when that may have it.
    page: Option<String>,
    /// The words of its box, when it needs one.
    although: Option<String>,
    /// It goes with the button.
    agreed: bool,
}

/// What the person answers.
pub enum Answer {
    /// Remove these, and only these.
    Remove(Vec<Asked>),
    /// None yet: a look at this page in the Microsoft Store first. The question stays.
    Look(String),
    Cancel,
}

/// From an app's icon to its words.
const WORDS: f32 = LIST_ICON + 8.0;

impl Question {
    pub fn new(asked: Vec<(Asked, Known)>) -> Question {
        let one = |(asked, icon): (Asked, Known)| {
            let shown = asked.goes.as_ref().ok();
            let although = shown.and_then(|s| words::although(&asked.app, s.back));
            let may = shown.is_some_and(|s| s.back == Back::Store);
            One {
                page: may.then(|| store_page(&family(&asked.app))).flatten(),
                agreed: shown.is_some() && although.is_none(),
                although,
                icon,
                asked,
            }
        };
        Question {
            apps: asked.into_iter().map(one).collect(),
            scroll: 0.0,
            open: None,
        }
    }

    fn asked(&self) -> Vec<Asked> {
        self.apps.iter().map(|o| o.asked.clone()).collect()
    }

    fn agreed(&self) -> Vec<Asked> {
        let agreed = self.apps.iter().filter(|o| o.agreed);
        agreed.map(|o| o.asked.clone()).collect()
    }

    /// Every app that can go, as if each had been agreed to (the pictures).
    pub fn all(&self) -> Vec<Asked> {
        let can = self.apps.iter().filter(|o| o.asked.goes.is_ok());
        can.map(|o| o.asked.clone()).collect()
    }

    /// What it says, from top to bottom.
    fn parts(&self) -> Vec<Part> {
        let going = self.apps.iter().filter(|o| o.asked.goes.is_ok()).count();
        let mut parts = Vec::new();
        if going > 0 {
            parts.extend(words::lost(going).map(Part::Says));
        }
        for (n, one) in self.apps.iter().enumerate() {
            let app = &one.asked.app;
            let maker = app.publisher().map(|p| format!(", {p}"));
            parts.push(Part::App {
                n,
                name: app.name().to_owned(),
                about: format!("{}{}", app.version(), maker.unwrap_or_default()),
                says: match &one.asked.goes {
                    Ok(shown) => {
                        let back =
                            words::comes_back(shown.back, app.left_store(), app.package.from_store);
                        vec![words::loses(app), back]
                    }
                    Err(why) => vec![words::stays(why)],
                },
            });
            if one.page.is_some() {
                parts.push(Part::Link {
                    n,
                    says: format!("{}: {}", words::OPEN_STORE, app.name()),
                });
            }
            if let Some(although) = &one.although {
                parts.push(Part::Box {
                    n,
                    says: although.clone(),
                });
            }
        }
        parts
    }
}

enum Part {
    Says(String),
    /// App `n`, with the sentences about it.
    App {
        n: usize,
        name: String,
        about: String,
        says: Vec<String>,
    },
    /// The way to app `n`'s page in the Microsoft Store.
    Link {
        n: usize,
        says: String,
    },
    /// App `n`'s own box.
    Box {
        n: usize,
        says: String,
    },
}

impl Part {
    /// All of it as a screen reader says it.
    fn said(&self) -> String {
        match self {
            Part::Says(s) => s.clone(),
            Part::App {
                name, about, says, ..
            } => format!("{name}, {about}. {}", says.join(" ")),
            Part::Link { says, .. } | Part::Box { says, .. } => says.clone(),
        }
    }
}

fn box_id() -> Id {
    Id::unique("debloat-question")
}

/// The box of app `n`.
fn tick_id(n: usize) -> Id {
    box_id().with(("although", n))
}

/// The link of app `n`.
fn link_id(n: usize) -> Id {
    box_id().with(("store", n))
}

/// Draws the question over the whole window. The answer, once there is one.
pub fn show(ui: &Ui, q: &mut Question) -> Option<Answer> {
    let title = words::title(&q.asked());
    let said: Vec<String> = q.parts().iter().map(Part::said).collect();
    let agreed = q.apps.iter().filter(|o| o.agreed).count();
    let dialog = Dialog {
        id: box_id(),
        title: &title,
        description: &said.join("\n"),
        button: &words::button(agreed),
        on: agreed > 0,
    };
    let mut scroll = q.scroll;
    let pressed = dialog::show(ui, &dialog, &mut scroll, &mut Said(q));
    q.scroll = scroll;
    if let (None, Some(page)) = (pressed, q.open.take()) {
        return Some(Answer::Look(page));
    }
    match pressed? {
        Pressed::Do => Some(Answer::Remove(q.agreed())),
        Pressed::Cancel => Some(Answer::Cancel),
    }
}

struct Said<'a>(&'a mut Question);

/// The lines of `s`, `width` wide.
fn broken(ui: &Ui, s: &str, width: f32) -> Vec<String> {
    lines(s, |s| text::width(ui, s, UI) <= width)
}

/// A part's lines, each with its look, and how far in they start.
fn laid(ui: &Ui, part: &Part, width: f32) -> (f32, Vec<(String, Style)>) {
    match part {
        Part::Says(s) => {
            let all = broken(ui, s, width).into_iter();
            (0.0, all.map(|l| (l, UI)).collect())
        }
        Part::App {
            name, about, says, ..
        } => {
            let width = width - WORDS;
            let head = lines(name, |s| text::width(ui, s, UI_BOLD) <= width);
            let mut all: Vec<(String, Style)> = head.into_iter().map(|l| (l, UI_BOLD)).collect();
            for s in std::iter::once(about).chain(says) {
                all.extend(broken(ui, s, width).into_iter().map(|l| (l, UI)));
            }
            (WORDS, all)
        }
        Part::Link { .. } => (WORDS, vec![(words::OPEN_STORE.to_owned(), UI)]),
        Part::Box { says, .. } => {
            let x = WORDS + BOX + 6.0;
            let all = broken(ui, says, width - x).into_iter();
            (x, all.map(|l| (l, UI)).collect())
        }
    }
}

/// The room under a part: an app's link and its own box stand close to it.
fn under(parts: &[Part], n: usize) -> f32 {
    match parts.get(n + 1) {
        Some(Part::Link { .. } | Part::Box { .. }) => 3.0,
        _ => UNDER,
    }
}

impl dialog::Words for Said<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let parts = self.0.parts();
        let high =
            |(n, p): (usize, &Part)| laid(ui, p, width).1.len() as f32 * LINE + under(&parts, n);
        parts.iter().enumerate().map(high).sum()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let parts = self.0.parts();
        let mut at_keys = None;
        let mut y = at.min.y;
        for (i, part) in parts.iter().enumerate() {
            let (x, all) = laid(ui, part, at.width());
            let size = vec2(at.width(), all.len() as f32 * LINE);
            let place = Rect::from_min_size(pos2(at.min.x, y), size);
            match part {
                Part::Box { n, says } => {
                    let place = place.with_min_x(at.min.x + WORDS);
                    let one = &mut self.0.apps[*n];
                    if the_box(ui, tick_id(*n), place, says, &mut one.agreed) {
                        at_keys = Some(place);
                    }
                }
                Part::Link { n, says } => {
                    let wide = text::width(ui, words::OPEN_STORE, UI);
                    let start = place.min + vec2(WORDS, 0.0);
                    let place = Rect::from_min_size(start, vec2(wide, LINE));
                    let (pressed, keys) = the_link(ui, link_id(*n), place, says);
                    if pressed {
                        self.0.open = self.0.apps[*n].page.clone();
                    }
                    if keys {
                        at_keys = Some(place);
                    }
                }
                _ => dialog::paragraph(ui, box_id().with(("said", i)), place, &part.said()),
            }
            if let Part::App { n, .. } = part {
                let icon = Rect::from_min_size(place.min, vec2(LIST_ICON, LIST_ICON));
                appicons::draw(ui, &self.0.apps[*n].icon, icon);
            }
            let ink = match part {
                Part::Link { .. } => t.group_text,
                _ => t.text,
            };
            for (l, style) in &all {
                text::draw(ui, pos2(at.min.x + x, y), l, *style, ink, t.content_bg);
                y += LINE;
            }
            y += under(&parts, i);
        }
        at_keys
    }
}

/// The link at `at`, `says` to a screen reader. Whether it was pressed, and whether it has the keys.
fn the_link(ui: &Ui, id: Id, at: Rect, says: &str) -> (bool, bool) {
    let resp = ui.interact(at, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Link, true, says));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
        list::focus_mark(ui, at.expand2(vec2(3.0, 1.0)), theme::get().text);
    }
    (resp.clicked(), resp.has_focus())
}

/// An app's own box at `at`, with the words beside it: a click on either ticks it, and Space does.
/// Whether it has the keys.
fn the_box(ui: &Ui, id: Id, at: Rect, says: &str, on: &mut bool) -> bool {
    let resp = ui.interact(at, id, Sense::click());
    // egui takes Enter for a click too, and a box is ticked with Space alone, as in Windows.
    let enter = ui.input(|i| i.key_pressed(Key::Enter)) && resp.has_focus();
    if resp.clicked() && !enter {
        *on = !*on;
        ui.ctx().request_repaint();
    }
    let now = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(Role::CheckBox, true, now, says));
    tick_box(ui, at.min + vec2(0.0, 1.0), now);
    if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
        list::focus_mark(ui, at.expand2(vec2(3.0, 1.0)), theme::get().text);
    }
    resp.has_focus()
}
