//! The question before a clean (#19): what goes, what the person loses, what stays, and what
//! happens to the files. Our own design, larger than the reference's box, as it says more. It
//! comes before every clean; nothing is cleaned without an answer to it.
//!
//! The box itself is the shared one (pages/dialog.rs).

use egui::accesskit::{Role, Toggled};
use egui::{Id, Key, Rect, Sense, Stroke, Ui, pos2, vec2};

use super::lines;
use crate::cleaning::clean::{How, Looked, words};
use crate::list;
use crate::pages::dialog::{self, Dialog, LINE, Pressed, UNDER};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;

/// What the person answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Clean(How),
    Cancel,
    /// Look anew at the same items: the numbers may have changed.
    LookAgain,
    /// Every file that would go; the question waits.
    Files,
}

pub struct Question {
    /// The number of the look it is about: a clean names it.
    pub look: u64,
    looked: Looked,
    /// The files can be deleted for good at once, too.
    deletes: bool,
    how: How,
    /// Every reason has its line.
    all_reasons: bool,
    /// Whether everything that nobody can see in use is named.
    all_names: bool,
    /// Being looked at anew: the numbers shown aren't the ones a clean would use.
    looking: bool,
    scroll: f32,
}

/// Where a fact's words start, and an answer's, right of its circle.
const WORDS: f32 = 64.0;
const ANSWER: f32 = 20.0;

/// What a paragraph's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Does {
    Reasons,
    Names,
    LookAgain,
    Files,
}

/// A paragraph of the question.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Part {
    /// In front of it: "You lose".
    label: &'static str,
    /// An answer to choose, by its heading.
    answer: Option<(How, &'static str)>,
    text: String,
    /// The button after it.
    button: Option<(String, Does)>,
}

const KEEP: &str = "Keep them, so you can undo.";
const DELETE: &str = "Delete them now.";
/// The same for one file.
const KEEP_IT: &str = "Keep it, so you can undo.";
const DELETE_IT: &str = "Delete it now.";

impl Question {
    /// Keeping is chosen beforehand, always: what can't be undone, the person chooses each time.
    pub fn new(look: u64, looked: Looked, deletes: bool) -> Question {
        Question {
            look,
            looked,
            deletes,
            how: How::Keep,
            all_reasons: false,
            all_names: false,
            looking: false,
            scroll: 0.0,
        }
    }

    /// What a new look found, asked for from the question. It can be more than was asked about, as
    /// a program was closed: keeping is chosen anew, as in every question.
    pub fn looked_again(&mut self, look: u64, looked: Looked) {
        self.look = look;
        self.looked = looked;
        self.looking = false;
        self.how = How::Keep;
    }

    /// As a click on "Delete them now" does.
    #[cfg(any(test, debug_assertions))]
    pub fn choose_delete(&mut self) {
        if self.choice() {
            self.how = How::DeleteNow;
        }
    }

    pub fn looking(&self) -> bool {
        self.looking
    }

    /// There is something to choose: files, and more than one thing that can be done with them.
    fn choice(&self) -> bool {
        self.deletes && self.looked.all.files > 0
    }

    /// What the box says, from top to bottom.
    fn parts(&self) -> Vec<Part> {
        let l = &self.looked;
        let mut out = vec![Part {
            label: "Goes",
            text: words::listed(l.goes.len()),
            button: Some(("Show the files".into(), Does::Files)),
            ..Part::default()
        }];
        let files = l.all.files > 0;
        let one = l.all.files == 1;
        let them = if one { "It stays" } else { "They stay" };
        let (keep_all, delete_all) = if one {
            (KEEP_IT, DELETE_IT)
        } else {
            (KEEP, DELETE)
        };
        let mut keep: String = match (self.deletes, one) {
            (true, true) => "The space is freed only when it is deleted for good.",
            (true, false) => "The space is freed only when they are deleted for good.",
            (false, true) => "It still takes its space.",
            (false, false) => "They still take their space.",
        }
        .into();
        if !l.loses.is_empty() {
            keep.push_str(&format!(
                " {them} in your account{}, and programs you run can read {}.",
                if self.deletes { " until then" } else { "" },
                if one { "it" } else { "them" }
            ));
        }
        if files {
            out.push(Part {
                answer: Some((How::Keep, keep_all)),
                text: keep,
                ..Part::default()
            });
        }
        if self.choice() {
            out.push(Part {
                answer: Some((How::DeleteNow, delete_all)),
                text: "The space is freed at once. Mister Cleaner can't undo this. Recovery \
                       programs may still find some of it."
                    .into(),
                ..Part::default()
            });
        }
        if l.added > 0 {
            out.push(Part {
                label: "Also",
                text: words::added(l.added),
                ..Part::default()
            });
        }
        if l.rest > 0 {
            out.push(Part {
                label: "Later",
                text: words::rest(l.all.files, l.rest),
                ..Part::default()
            });
        }
        if files && l.all.folders > 0 {
            out.push(Part {
                label: "Also",
                text: words::folders_too(l.all.folders, self.how == How::Keep),
                ..Part::default()
            });
        }
        if l.partial {
            out.push(Part {
                label: "Later",
                text: words::MORE.into(),
                ..Part::default()
            });
        }
        if !l.loses.is_empty() {
            out.push(Part {
                label: "You lose",
                text: l.loses.join(", "),
                ..Part::default()
            });
        }
        if let Some((text, more)) = words::close_first(&l.unseen, self.all_names) {
            out.push(Part {
                label: "Close",
                text,
                button: (more > 0).then(|| (format!("and {more} more"), Does::Names)),
                ..Part::default()
            });
        }
        if let Some(text) = words::databases(l.databases) {
            out.push(Part {
                label: "Stays",
                text,
                ..Part::default()
            });
        }
        let last = l.open.len().saturating_sub(1);
        for (n, program) in l.open.iter().enumerate() {
            out.push(Part {
                label: "Stays",
                text: words::open(program),
                button: (n == last).then(|| ("Look again".into(), Does::LookAgain)),
                ..Part::default()
            });
        }
        let (stays, more) = words::stays(&l.all, self.all_reasons);
        let last = stays.len().saturating_sub(1);
        for (n, text) in stays.into_iter().enumerate() {
            let what = if more == 1 { "reason" } else { "reasons" };
            out.push(Part {
                label: "Stays",
                text,
                button: (n == last && more > 0)
                    .then(|| (format!("and {more} more {what}"), Does::Reasons)),
                ..Part::default()
            });
        }
        if l.all.registry > 0 && self.how == How::DeleteNow {
            out.push(Part {
                label: "Goes",
                text: format!(
                    "{} too; no backup stays. {}",
                    words::entries(l.all.registry),
                    words::OLD_RECORD
                ),
                ..Part::default()
            });
        } else if l.all.registry > 0 {
            let backup = "A small backup is kept, so you can undo; it can show names of files \
                          you opened.";
            out.push(Part {
                label: if files { "Also" } else { "" },
                text: if files {
                    format!("{}. {backup}", words::entries(l.all.registry))
                } else {
                    backup.into()
                },
                ..Part::default()
            });
        }
        // All of it by name, with number and size: also what costs the person nothing.
        out.extend(l.goes.iter().map(|g| Part {
            label: "Goes",
            text: words::goes(g),
            ..Part::default()
        }));
        out
    }

    /// The question as a screen reader has it when it opens.
    fn description(&self) -> String {
        let said = |p: &Part| {
            let label = match p.label {
                "" => String::new(),
                l => format!("{l}: "),
            };
            let head = p.answer.map(|(_, h)| format!("{h} ")).unwrap_or_default();
            let more = match &p.button {
                Some((b, Does::Reasons | Does::Names)) => format!(" {b}"),
                _ => String::new(),
            };
            format!("{label}{head}{}{more}", p.text)
        };
        let goes = self.looked.goes.len();
        let mut parts = self.parts();
        // Not read out one by one: each has a line of its own in the box.
        parts.truncate(parts.len() - goes);
        let all: Vec<String> = parts.iter().map(said).collect();
        all.join("\n")
    }

    fn act(&mut self, does: Does) -> Option<Answer> {
        match does {
            Does::Reasons => self.all_reasons = true,
            Does::Names => self.all_names = true,
            Does::LookAgain if !self.looking => {
                self.looking = true;
                return Some(Answer::LookAgain);
            }
            // The files of the old look: a new one is on its way.
            Does::Files if !self.looking => return Some(Answer::Files),
            Does::LookAgain | Does::Files => {}
        }
        None
    }
}

fn box_id() -> Id {
    Id::unique("clean-question")
}

fn radio_id(how: How) -> Id {
    box_id().with(("answer", how == How::Keep))
}

/// Draws the question over the whole window. The answer, once there is one.
pub fn show(ui: &Ui, q: &mut Question) -> Option<Answer> {
    let title = words::question(&q.looked.all, q.how);
    let (description, button) = (q.description(), words::clean_button(&q.looked.all, q.how));
    let dialog = Dialog {
        id: box_id(),
        title: &title,
        description: &description,
        button: &button,
        on: !q.looking,
    };
    let mut scroll = q.scroll;
    let mut said = Said { q, answer: None };
    let pressed = dialog::show(ui, &dialog, &mut scroll, &mut said);
    let answer = said.answer;
    q.scroll = scroll;
    match pressed {
        Some(Pressed::Do) => Some(Answer::Clean(q.how)),
        Some(Pressed::Cancel) => Some(Answer::Cancel),
        None => answer,
    }
}

/// The question's words in the box, and what a button among them asked for.
struct Said<'a> {
    q: &'a mut Question,
    answer: Option<Answer>,
}

impl Said<'_> {
    fn laid(&self, ui: &Ui, width: f32) -> Vec<Laid> {
        let parts = self.q.parts().into_iter();
        let indent = |p: &Part| match p.answer {
            Some(_) if self.q.choice() => ANSWER,
            None if !p.label.is_empty() => WORDS,
            _ => 0.0,
        };
        parts
            .map(|p| {
                let x = indent(&p);
                lay(ui, p, x, width - x)
            })
            .collect()
    }
}

/// A paragraph with its lines broken.
struct Laid {
    part: Part,
    /// How far in its words start.
    x: f32,
    lines: Vec<String>,
    /// Where its button is, from the paragraph's words: on its last line, or on one of its own.
    button: Option<egui::Vec2>,
    height: f32,
}

fn lay(ui: &Ui, part: Part, x: f32, width: f32) -> Laid {
    let broken = lines(&part.text, |s| text::width(ui, s, UI) <= width);
    let head = f32::from(u8::from(part.answer.is_some())) * LINE;
    let mut height = head + LINE * broken.len() as f32;
    let button = part.button.as_ref().map(|(b, _)| {
        let end = broken.last().map_or(0.0, |l| text::width(ui, l, UI));
        if end + 8.0 + text::width(ui, b, UI) + 2.0 <= width {
            vec2(end + 8.0, height - LINE)
        } else {
            height += LINE;
            vec2(0.0, height - LINE)
        }
    });
    Laid {
        part,
        x,
        lines: broken,
        button,
        height,
    }
}

impl dialog::Words for Said<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let laid = self.laid(ui, width);
        laid.iter().map(|l| l.height + UNDER).sum()
    }

    fn start(&self) -> Option<Id> {
        self.q.choice().then(|| radio_id(self.q.how))
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let laid = self.laid(ui, at.width());
        let q = &mut *self.q;
        let t = theme::get();
        let bg = t.content_bg;
        let ctx = ui.ctx().clone();
        let inside = ui;
        let (x, mut y) = (at.min.x, at.min.y);
        let keys = list::keyboard_in_use(&ctx);
        // The place of what has the keys.
        let mut at_keys = None;
        // One press moves once: the answer it goes to has the keys in this frame already.
        let mut arrow = ctx.input(|i| {
            let keys = [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ];
            keys.iter().any(|k| i.key_pressed(*k))
        });
        for (n, l) in laid.iter().enumerate() {
            let mut line = y;
            // An answer to choose has its heading on its circle, and its words under it.
            let (head, down) = match l.part.answer {
                Some(_) if q.choice() => ("", LINE),
                Some((_, head)) => (head, 0.0),
                None => (l.part.label, 0.0),
            };
            let said = format!("{head} {}", l.part.text);
            let size = vec2(at.width(), l.height - down);
            let place = Rect::from_min_size(pos2(x, y + down), size);
            dialog::paragraph(inside, box_id().with(("said", n)), place, said.trim());
            if let Some((how, head)) = l.part.answer {
                let row = Rect::from_min_size(pos2(x, y), vec2(at.width(), l.height));
                if q.choice() {
                    let chosen = q.how == how;
                    // The answers are one stop for Tab; the arrows go between them.
                    let sense = if chosen { Sense::click() } else { Sense::CLICK };
                    let resp = inside.interact(row, radio_id(how), sense);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(Role::RadioButton, true, chosen, head)
                    });
                    ctx.accesskit_node_builder(resp.id, |b| {
                        b.set_description(l.part.text.as_str());
                        b.set_toggled(Toggled::from(chosen));
                    });
                    if resp.clicked() && !chosen {
                        choose(&ctx, q, how);
                    }
                    if resp.has_focus() {
                        ctx.memory_mut(|m| m.set_focus_lock_filter(resp.id, ARROWS));
                        at_keys = Some(row);
                        if keys {
                            list::focus_mark(inside, row.expand2(vec2(3.0, 2.0)), t.text);
                        }
                        let other = match how {
                            How::Keep => How::DeleteNow,
                            How::DeleteNow => How::Keep,
                        };
                        if std::mem::take(&mut arrow) {
                            choose(&ctx, q, other);
                        }
                    }
                    let p = inside.painter();
                    let c = pos2(x + 6.5, y + 7.5);
                    p.circle(c, 5.5, t.box_fill, Stroke::new(1.0, t.choice_border));
                    if chosen {
                        p.circle_filled(c, 2.8, t.tick);
                    }
                }
                text::draw(inside, pos2(x + l.x, line), head, UI_BOLD, t.text, bg);
                line += LINE;
            } else if !l.part.label.is_empty() {
                text::draw(inside, pos2(x, line), l.part.label, UI, t.panel_dim, bg);
            }
            let wx = x + l.x;
            for s in &l.lines {
                text::draw(inside, pos2(wx, line), s, UI, t.text, bg);
                line += LINE;
            }
            if let (Some(off_words), Some((label, does))) = (l.button, &l.part.button) {
                let size = vec2(text::width(inside, label, UI), LINE);
                let b = Rect::from_min_size(pos2(wx, y) + off_words, size);
                let off = matches!(does, Does::LookAgain | Does::Files) && q.looking;
                let resp = inside.interact(b, box_id().with(does), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, !off, label));
                let style = Style {
                    underline: !off,
                    ..UI
                };
                let color = if off { t.panel_dim } else { t.group_text };
                text::draw(inside, b.min, label, style, color, bg);
                if resp.hovered() && !off {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.has_focus() {
                    at_keys = Some(b);
                    if keys {
                        list::focus_mark(inside, b.expand(2.0), t.text);
                    }
                }
                if resp.clicked() {
                    self.answer = q.act(*does);
                }
            }
            y += l.height + UNDER;
        }
        at_keys
    }
}

const ARROWS: egui::EventFilter = egui::EventFilter {
    tab: false,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: false,
};

fn choose(ctx: &egui::Context, q: &mut Question, how: How) {
    q.how = how;
    ctx.memory_mut(|m| m.request_focus_with_filter(radio_id(how), ARROWS));
    ctx.request_repaint();
}

// The words are drawn by Windows (text.rs).
#[cfg(all(test, windows))]
mod tests;
