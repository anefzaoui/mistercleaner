//! The bar above the open section for what the person has to know about Mister Cleaner's own data
//! (#16): the data folder's note (startup.rs), a settings file read only in part, damaged or not
//! saved, a save that failed (prefs.rs). One notice at a time, the next when it is closed; the
//! page below keeps its measured positions, from the bar's lower edge. Our own: the reference has
//! no such bar.

use std::collections::VecDeque;

use egui::{Id, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets::fill_px;

/// The text's distance from the bar's edges, and its lines' pitch.
const PAD: (f32, f32) = (16.0, 6.0);
const LINE: f32 = 14.0;
/// The most lines shown. With them the bar is as high as what the default window has over the
/// reference screen (metrics.rs), so no page is cut off below it.
const MOST_LINES: usize = 5;
/// The buttons, one under the other at the right.
const BUTTON: (f32, f32) = (156.0, 22.0);
const GAP: f32 = 4.0;
/// Ends a text too long for the bar.
const REST: &str = "... (the log has the rest)";

/// What a notice is about: what closing it, or its button, does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// The data folder's note: closing it removes the note.
    DataFolder,
    /// Crash reports are off in this run: closing it keeps the reason, so that it isn't said again.
    CrashReports,
    /// How the settings file was found.
    Found,
    /// Custom Clean's saved ticks, when they can't be used.
    Ticks,
    /// A save that failed.
    Unsaved,
    /// How starting with new settings went.
    NewStart,
    /// A clean, an undo or a deletion for good that was cut off, found at this start.
    CutClean,
    CutUndo,
    CutDeletion,
    /// The damaged list of kept files: closing it says that it was read.
    KeptList,
    /// That list, written by a newer Mister Cleaner.
    NewerList,
}

/// What its button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    StartFresh,
    SaveAgain,
    /// Undo this clean, from the start or where an undo of it was cut off.
    Undo(u64),
    GoOn(u64),
    /// Shows the earlier cleans; the notice was about this.
    PastCleans(About),
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Act::StartFresh => "Start with new settings",
            Act::SaveAgain => "Try again",
            Act::Undo(_) => "Undo",
            Act::GoOn(_) => "Go on",
            Act::PastCleans(_) => "Past cleans",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub about: About,
    pub text: String,
    /// What the button does, on lines of its own under the text: never cut off.
    pub hint: Option<&'static str>,
    pub act: Option<Act>,
}

/// What the person asked of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Close(About),
    Do(Act),
}

type For = (f32, f32, Option<&'static str>);

/// The notices waiting; the first is shown.
#[derive(Default)]
pub struct Bar {
    waiting: VecDeque<Notice>,
    /// The first one's lines, for a width, a scale and a hint: measured once, not at each frame.
    lines: Option<(For, Vec<String>)>,
}

impl Bar {
    /// Add `n`, in place of one about the same thing. It goes to the log as well, whole.
    pub fn put(&mut self, n: Notice) {
        tracing::info!("said in the window: {}", n.text);
        match self.waiting.iter_mut().find(|w| w.about == n.about) {
            Some(old) => *old = n,
            None => self.waiting.push_back(n),
        }
        self.lines = None;
    }

    /// Say `text` first in the notice about `about`, so that it is seen with it and never cut off;
    /// false when there is none.
    pub fn say_first(&mut self, about: About, text: &str) -> bool {
        let Some(n) = self.waiting.iter_mut().find(|w| w.about == about) else {
            return false;
        };
        tracing::info!("said in the window: {text}");
        n.text = format!("{text} {}", n.text);
        self.lines = None;
        true
    }

    /// Take out the notice about `about`: its text, if there was one.
    pub fn close(&mut self, about: About) -> Option<String> {
        let at = self.waiting.iter().position(|n| n.about == about)?;
        self.lines = None;
        self.waiting.remove(at).map(|n| n.text)
    }

    /// `was` in the text of the notice about `about` now reads `is`.
    pub fn reword(&mut self, about: About, was: &str, is: &str) {
        if let Some(n) = self.waiting.iter_mut().find(|w| w.about == about) {
            n.text = n.text.replacen(was, is, 1);
            self.lines = None;
        }
    }

    #[cfg(test)]
    pub fn waiting(&self) -> Vec<&Notice> {
        self.waiting.iter().collect()
    }

    /// Draws the first notice at the top of `content`; what is left for the page, and what was
    /// asked. `off`: why a button can't be pressed now, said where its hint is; Close always can.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        content: Rect,
        off: impl Fn(Act) -> Option<&'static str>,
    ) -> (Rect, Option<Asked>) {
        let Some(n) = self.waiting.front() else {
            return (content, None);
        };
        let room = content.width() - 3.0 * PAD.0 - BUTTON.0;
        let off = n.act.and_then(off);
        let hint = off.or(n.hint);
        let shape = (room, ui.ctx().pixels_per_point(), hint);
        if self.lines.as_ref().is_none_or(|(f, _)| *f != shape) {
            let width = |s: &str| text::width(ui, s, UI);
            let hint = hint.map_or(vec![], |h| wrap(h, room, MOST_LINES, width));
            let mut lines = wrap(&n.text, room, MOST_LINES - hint.len(), width);
            lines.extend(hint);
            self.lines = Some((shape, lines));
        }
        let lines = self.lines.as_ref().map_or(&[][..], |(_, l)| l);

        let t = theme::get();
        let buttons = 2.0 * BUTTON.1 + GAP;
        let h = 2.0 * PAD.1 + (LINE * lines.len() as f32).max(buttons);
        let (bar, rest) = content.split_top_bottom_at_y(content.min.y + h);
        fill_px(ui, bar, t.border);
        fill_px(ui, bar.with_max_y(bar.max.y - 1.0), t.tint);
        let top_left = bar.min + vec2(PAD.0, PAD.1);
        for (i, line) in lines.iter().enumerate() {
            let at = top_left + vec2(0.0, LINE * i as f32);
            text::draw(ui, at, line, UI, t.text, t.tint);
        }
        // One text for a screen reader, said when it appears.
        let cell = Rect::from_min_size(top_left, vec2(room, LINE * lines.len() as f32));
        let label = ui.interact(cell, Id::unique("mcl-notice"), Sense::hover());
        let whole = [n.text.as_str(), hint.unwrap_or_default()].join(" ");
        label.widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, whole.trim()));
        ui.ctx().accesskit_node_builder(label.id, |node| {
            node.set_live(accesskit::Live::Polite);
        });

        let mut asked = None;
        let mut at = Rect::from_min_size(
            pos2(bar.max.x - PAD.0 - BUTTON.0, top_left.y),
            vec2(BUTTON.0, BUTTON.1),
        );
        if let Some(act) = n.act {
            if button(ui, at, act.label(), true, off.is_none()) {
                asked = Some(Asked::Do(act));
            }
            at = at.translate(vec2(0.0, BUTTON.1 + GAP));
        }
        if button(ui, at, "Close", false, true) {
            asked = Some(Asked::Close(n.about));
        }
        (rest, asked)
    }
}

/// `text` in lines at most `room` wide, broken after a space or a path's backslash; at most
/// `most`, the last then saying where the rest is.
fn wrap(text: &str, room: f32, most: usize, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = vec![(String::new(), 0.0)];
    // Without kerning (GDI's), a line is as wide as its pieces together.
    for piece in text.split_inclusive([' ', '\\']) {
        let (w, bare) = (width(piece), width(piece.trim_end()));
        let last = lines.len() - 1;
        if lines[last].1 > 0.0 && lines[last].1 + bare > room {
            lines.push((String::new(), 0.0));
        }
        let last = lines.len() - 1;
        lines[last].0.push_str(piece);
        lines[last].1 += w;
    }
    if lines.len() > most {
        lines.truncate(most);
        let (line, w) = &mut lines[most - 1];
        let rest = width(REST);
        while *w + rest > room {
            let Some(last) = line.split_inclusive([' ', '\\']).next_back() else {
                break;
            };
            *w -= width(last);
            line.truncate(line.len() - last.len());
        }
        *line = format!("{}{REST}", line.trim_end());
    }
    lines
        .into_iter()
        .map(|(line, _)| line.trim_end().to_owned())
        .collect()
}

/// A button of the bar: `primary` in the action colour, grey when it isn't `on`. True when clicked,
/// by the mouse or by Enter or Space on it.
fn button(ui: &mut Ui, r: Rect, label: &'static str, primary: bool, on: bool) -> bool {
    let t = theme::get();
    let resp = ui.interact(
        r,
        button_id(label),
        if on { Sense::click() } else { Sense::hover() },
    );
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, on, label));
    let (bg, fg, border, style) = match (primary, resp.hovered()) {
        _ if !on => (t.action_off_bg, t.action_off_text, t.action_off_bg, UI_BOLD),
        (true, false) => (t.action, t.action_text, t.action, UI_BOLD),
        (true, true) => (t.action_hover, t.action_text, t.action_hover, UI_BOLD),
        (false, false) => (t.button_bg, t.text, t.button_border, UI),
        (false, true) => (t.button_hover_bg, t.text, t.button_hover_border, UI),
    };
    fill_px(ui, r, border);
    fill_px(ui, r.shrink(1.0), bg);
    text::draw_centered(ui, r.center().x, r.min.y + 4.0, label, style, fg, bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.shrink(2.0), fg);
    }
    on && resp.clicked()
}

/// A button's own id (its keyboard focus is kept by it).
pub fn button_id(label: &str) -> Id {
    Id::unique(("mcl-notice-button", label))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character 1 wide.
    fn chars(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn a_text_breaks_at_spaces_and_in_paths() {
        assert_eq!(wrap("one two three", 8.0, 5, chars), ["one two", "three"]);
        assert_eq!(
            wrap(r"kept as C:\data\logs\x", 12.0, 5, chars),
            [r"kept as C:\", r"data\logs\x"]
        );
        // A piece wider than the bar has a line of its own.
        assert_eq!(wrap("a bbbbbbbb c", 4.0, 5, chars), ["a", "bbbbbbbb", "c"]);
        assert_eq!(wrap("", 4.0, 5, chars), [""]);
    }

    #[test]
    fn a_text_too_long_says_where_the_rest_is() {
        let long = "word ".repeat(100);
        let lines = wrap(&long, 40.0, 4, chars);
        assert_eq!(lines.len(), 4);
        assert!(lines[3].ends_with(REST), "{lines:?}");
        assert!(lines.iter().all(|l| chars(l) <= 40.0), "{lines:?}");
    }

    /// With its most lines the bar leaves a page the reference screen's height in the default
    /// window.
    #[test]
    fn the_highest_bar_leaves_the_page_its_measured_height() {
        use crate::metrics as m;
        let bar = 2.0 * PAD.1 + LINE * MOST_LINES as f32;
        let content = m::CLIENT_H - m::HEADER_H - m::BOTTOM_H;
        assert!(content - bar >= m::REF_CONTENT_H, "{}", content - bar);
        assert!(2.0 * BUTTON.1 + GAP <= LINE * MOST_LINES as f32);
    }

    #[test]
    fn one_notice_about_each_thing() {
        let mut bar = Bar::default();
        let n = |about, text: &str| Notice {
            about,
            text: text.into(),
            hint: None,
            act: None,
        };
        bar.put(n(About::DataFolder, "a"));
        bar.put(n(About::Unsaved, "b"));
        bar.put(n(About::Unsaved, "c"));
        let texts: Vec<_> = bar.waiting().iter().map(|n| n.text.clone()).collect();
        assert_eq!(texts, ["a", "c"]);
        bar.close(About::DataFolder);
        assert_eq!(bar.waiting()[0].text, "c");
    }
}
