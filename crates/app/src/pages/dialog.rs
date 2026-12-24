//! A box over the window that asks before something is done: a title, what will happen, a button
//! that does it, and Cancel. The window behind it is dimmed and out of reach; Tab stays inside;
//! Escape, Cancel and the cross close it. What it says scrolls when the window is too low for it
//! (its bar, the wheel, Page Up and Page Down); the title and the buttons stay.
//!
//! Its buttons don't have the keys at first, so Enter can't do what nobody read about: the keys
//! start where the words say ([`Words::start`]), else on the box itself, which a screen reader
//! reads out whole. When it closes, what had them before has them again.
//!
//! A screen reader presses by name, wherever something is: while the box is open, what is behind it is
//! told as off, on every page and in the lists on the left, and a press on it that comes anyway is
//! dropped before the page sees it ([`Behind`]).
//!
//! For half a second after it opens, or after what it asks has changed, no click presses anything in
//! it: the second click of a double-click would answer a question that nobody has read.

use std::collections::{HashMap, HashSet};

use egui::accesskit::{Node, NodeId, Role};
use egui::{Id, Key, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::list;
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::widgets::fill_px;

/// The box: its width, its height at most, its margins, and the strip at its top.
const WIDTH: f32 = 600.0;
const MOST: f32 = 480.0;
const PAD: f32 = 16.0;
const STRIP: f32 = 24.0;
/// The room it leaves around it in a small window.
const AROUND: f32 = 16.0;
/// A button: its width at least and its height, and its width at most.
const BUTTON: (f32, f32) = (140.0, 30.0);
const BUTTON_MOST: f32 = 220.0;
/// The top of the title and of the first button; and of the words, under the title.
const HEAD: f32 = STRIP + 14.0;
const WORDS: f32 = HEAD + 32.0;
/// A line of the title, and how many it has at most.
const TITLE_LINE: f32 = 18.0;
const TITLE_LINES: usize = 3;
/// A line of its words.
pub const LINE: f32 = 17.0;
const HEADING: Style = Style {
    face: "Tahoma",
    px: 14,
    bold: true,
    underline: false,
};

/// How long no click presses anything in it, in seconds.
const UNREAD: f64 = 0.5;

/// What the box asks.
pub struct Dialog<'a> {
    /// Its own among the boxes of the program.
    pub id: Id,
    pub title: &'a str,
    /// All its words, for a screen reader.
    pub description: &'a str,
    /// The button that does it, named by what it does: "Clean 412 files".
    pub button: &'a str,
    /// It can be pressed.
    pub on: bool,
}

/// What the person pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Do,
    Cancel,
}

/// What a box says, between its title and its lower edge, left of the buttons.
///
/// Whoever draws words of its own gives each paragraph a node as [`paragraph`] does: the box's
/// description, which has them all, reaches no reader on Windows 7 and 8.1, and can't be gone
/// through line by line on any Windows.
pub trait Words {
    /// How high it is, `width` wide.
    fn height(&mut self, ui: &Ui, width: f32) -> f32;
    /// Draws it from `at`'s top-left, `at` wide. The place of what has the keys, if it is in it:
    /// the box brings that into view.
    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect>;
    /// What has the keys when the box opens.
    fn start(&self) -> Option<Id> {
        None
    }
}

/// Paragraphs, one under the other.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Startup's switch (#22) and Run Cleaner (#19) ask with it"
    )
)]
pub struct Plain<'a>(pub &'a [String]);

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Startup's switch (#22) and Run Cleaner (#19) ask with it"
    )
)]
impl Plain<'_> {
    fn broken(&self, ui: &Ui, width: f32) -> Vec<Vec<String>> {
        let fits = |s: &str| text::width(ui, s, UI) <= width;
        let paragraphs = self.0.iter();
        paragraphs.map(|p| super::custom::lines(p, fits)).collect()
    }
}

/// A paragraph at `at`, for screen readers: `said` is all of it, its label included.
pub fn paragraph(ui: &Ui, id: Id, at: Rect, said: &str) {
    ui.interact(at, id, Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, said));
}

/// The gap under a paragraph.
pub const UNDER: f32 = 9.0;

impl Words for Plain<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let all = self.broken(ui, width);
        all.iter().map(|p| p.len() as f32 * LINE + UNDER).sum()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let mut y = at.min.y;
        for (n, broken) in self.broken(ui, at.width()).into_iter().enumerate() {
            let size = vec2(at.width(), broken.len() as f32 * LINE);
            let place = Rect::from_min_size(pos2(at.min.x, y), size);
            paragraph(ui, ui.scope_id().with(("said", n)), place, &self.0[n]);
            for line in broken {
                text::draw(ui, pos2(at.min.x, y), &line, UI, t.text, t.content_bg);
                y += LINE;
            }
            y += UNDER;
        }
        None
    }
}

/// `s` as it fits in `width`: whole, or cut with "…". Measured from its start and no further than
/// it has to be: the picture of a very long text would be larger than a texture may be.
fn cut(ui: &Ui, s: &str, style: Style, width: f32) -> String {
    let mut short = String::new();
    for (at, c) in s.char_indices() {
        let kept = &s[..at + c.len_utf8()];
        if text::width(ui, kept, style) > width {
            return format!("{short}…");
        }
        if text::width(ui, &format!("{}…", kept.trim_end()), style) <= width {
            short = kept.trim_end().to_string();
        }
    }
    s.to_string()
}

/// The title's lines: a name in it can be of any length.
fn title_lines(ui: &Ui, title: &str, width: f32) -> Vec<String> {
    let mut all = super::custom::lines(title, |s| text::width(ui, s, HEADING) <= width);
    if all.len() > TITLE_LINES {
        let rest = all.split_off(TITLE_LINES - 1);
        // What is left of it on one line, cut at its end.
        all.push(cut(ui, &format!("{}…", rest[0]), HEADING, width));
    }
    all
}

/// Draws the box over the whole window. What was pressed, once something was; the caller then
/// stops showing it. `scroll`: how far its words are scrolled, 0 at first, kept by the caller.
pub fn show(ui: &Ui, d: &Dialog, scroll: &mut f32, words: &mut dyn Words) -> Option<Pressed> {
    let ctx = ui.ctx().clone();
    let full = ctx.content_rect();
    let area = egui::Area::new(d.id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(full.min);
    // What had the keys has them again when the box closes.
    let before = d.id.with("before");
    let now = ctx.cumulative_pass_nr();
    let focused = ctx.memory(|m| m.focused());
    let opening = ctx.data_mut(|m| {
        let last = m.get_temp::<u64>(d.id);
        m.insert_temp(d.id, now);
        let opening = last.is_none_or(|l| now > l + 1);
        if opening {
            m.insert_temp(before, focused);
        }
        opening
    });
    let unread = unread(&ctx, d, opening);
    let layer = area.layer();
    let shown = area.show(&ctx, |ui| {
        ui.set_clip_rect(full);
        ui.allocate_rect(full, Sense::CLICK | Sense::DRAG);
        ui.painter()
            .rect_filled(full, 0.0, egui::Color32::from_black_alpha(120));
        body(ui, full, d, scroll, words, (opening, unread))
    });
    // Also when it was just answered: readers are told of the box once more, and what they ask for
    // until they hear that it is gone was meant for this page.
    ctx.plugin_or_default::<Behind>().lock().open = Some(d.id);
    if shown.inner.is_none() {
        // Tab stays inside, from the next pass on; not after it closes, as the page couldn't take
        // the keys back then.
        ctx.memory_mut(|m| m.set_modal_layer(layer));
    } else if let Some(id) = ctx.data(|m| m.get_temp::<Option<Id>>(before)).flatten() {
        ctx.memory_mut(|m| m.request_focus(id));
    }
    shown.inner
}

/// Keeps screen readers and UI Automation out of the page behind an open box. Their requests name a
/// node, so neither the layer over the page nor the dimming stops them.
#[derive(Default)]
struct Behind {
    /// The box this pass draws.
    open: Option<Id>,
    /// When the tree last told has a box: it and all in it. Nothing yet in the frame that lays it out.
    inside: Option<HashSet<NodeId>>,
}

impl egui::Plugin for Behind {
    fn debug_name(&self) -> &'static str {
        "behind the open box"
    }

    /// Where the requests arrive, before any page asks for them.
    fn input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(inside) = &self.inside {
            input.events.retain(|e| match e {
                egui::Event::AccessKitActionRequest(r) => inside.contains(&r.target_node),
                _ => true,
            });
        }
    }

    fn output_hook(&mut self, _: &egui::Context, output: &mut egui::FullOutput) {
        // Said anew by each pass that has a box.
        self.inside = self.open.take().map(|open| {
            let tree = output.platform_output.accesskit_update.as_mut();
            tree.map(|t| only_the_box(&mut t.nodes, open.accesskit_id()))
                .unwrap_or_default()
        });
    }
}

/// Tells every node as off but the box's own and those it stands in; the box's own.
fn only_the_box(nodes: &mut [(NodeId, Node)], open: NodeId) -> HashSet<NodeId> {
    let children: HashMap<NodeId, Vec<NodeId>> = nodes
        .iter()
        .map(|(id, n)| (*id, n.children().to_vec()))
        .collect();
    let mut inside = HashSet::new();
    let mut next = vec![open];
    while let Some(id) = next.pop() {
        if let Some(children) = children.get(&id)
            && inside.insert(id)
        {
            next.extend(children);
        }
    }
    let mut around = HashSet::new();
    let mut at = open;
    while let Some((id, _)) = children.iter().find(|(_, c)| c.contains(&at))
        && around.insert(*id)
    {
        at = *id;
    }
    for (id, node) in nodes {
        // The window itself is never off, also before the box has a node.
        if !inside.contains(id) && !around.contains(id) && node.role() != Role::Window {
            node.set_disabled();
        }
    }
    inside
}

/// Whether nobody can have read yet what the box asks: it, its button or whether that can be pressed is
/// new. It lasts until a mouse button that was held meanwhile is up: that press was meant for what
/// was there before. One that goes down only now is meant for what is there.
fn unread(ctx: &egui::Context, d: &Dialog, opening: bool) -> bool {
    let (now, held) = ctx.input(|i| {
        let p = &i.pointer;
        let before = p.any_down() && !p.any_pressed();
        (i.time, before || p.any_released())
    });
    let id = d.id.with("read");
    let asks = Id::unique((d.title, d.button, d.on));
    let (since, read) = ctx.data_mut(|m| {
        let last = m.get_temp::<(Id, f64, bool)>(id);
        let same = last.filter(|(asked, ..)| !opening && *asked == asks);
        let (since, read) = match same {
            Some((_, since, read)) => (since, read || (now >= since + UNREAD && !held)),
            None => (now, false),
        };
        m.insert_temp(id, (asks, since, read));
        (since, read)
    });
    if !read {
        // Without it the last frame would stay, which takes no click.
        let left = (since + UNREAD - now).max(0.02);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    !read
}

fn body(
    ui: &mut Ui,
    full: Rect,
    d: &Dialog,
    scroll: &mut f32,
    words: &mut dyn Words,
    (opening, unread): (bool, bool),
) -> Option<Pressed> {
    let t = theme::get();
    let bg = t.content_bg;
    let ctx = ui.ctx().clone();
    let mut pressed = None;

    // Its size, from what it says.
    let width = WIDTH.min(full.width() - 2.0 * AROUND);
    let label = cut(ui, d.button, UI_BOLD, BUTTON_MOST - 24.0);
    let label = text::width(ui, &label, UI_BOLD).ceil() + 24.0;
    let button_w = label.clamp(BUTTON.0, BUTTON_MOST);
    let mut across = width - 3.0 * PAD - button_w;
    let title = title_lines(ui, d.title, across);
    let top = WORDS + title.len().saturating_sub(1) as f32 * TITLE_LINE;
    let mut content = words.height(ui, across);
    let buttons = HEAD + 2.0 * BUTTON.1 + 8.0 + PAD;
    let most = MOST.min(full.height() - 2.0 * AROUND);
    let height = (top + content + 8.0).max(buttons).min(most);
    // Its scroll bar takes some of the words' width.
    let scrolls = top + content + 8.0 > most;
    if scrolls {
        across -= list::BAR_W;
        content = words.height(ui, across);
    }
    let ppp = ctx.pixels_per_point();
    let whole = |v: f32| (v * ppp).round() / ppp;
    let size = vec2(whole(width), whole(height));
    let c = full.center() - size / 2.0;
    let r = Rect::from_min_size(pos2(whole(c.x), whole(c.y)), size);

    let dialog = ui.interact(r, d.id, Sense::focusable_noninteractive());
    ctx.accesskit_node_builder(dialog.id, |b| {
        b.set_role(Role::Dialog);
        b.set_modal();
        b.set_label(d.title);
        b.set_description(d.description);
    });
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).accessibility_parent(dialog.id));
    let ui = &mut ui;
    let strip = Rect::from_min_size(r.min, vec2(r.width(), STRIP));
    fill_px(ui, r, t.border);
    fill_px(ui, r.shrink(1.0), bg);
    fill_px(ui, strip, t.header_bg);
    for (n, line) in title.iter().enumerate() {
        let at = r.min + vec2(PAD, HEAD + n as f32 * TITLE_LINE);
        text::draw(ui, at, line, HEADING, t.text, bg);
    }

    // What it says, scrolled when the window is too low for it.
    let keys = list::keyboard_in_use(&ctx);
    let x = r.min.x + PAD;
    let view = Rect::from_min_max(
        pos2(x - 4.0, r.min.y + top),
        pos2(r.max.x - PAD - button_w - 8.0, r.max.y - 8.0),
    );
    let over = (content - view.height()).max(0.0);
    if ui.rect_contains_pointer(view) {
        *scroll -= ui.input(|i| i.smooth_scroll_delta.y);
    }
    let page = (view.height() - LINE).max(LINE);
    let key = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    *scroll += page * (f32::from(key(Key::PageDown)) - f32::from(key(Key::PageUp)));
    *scroll = scroll.clamp(0.0, over).round();
    if scrolls {
        let track = Rect::from_min_max(pos2(view.max.x - list::BAR_W, view.min.y), view.max);
        // Counted in lines: an arrow of the bar moves by one.
        let mut line = *scroll / LINE;
        let (all, shown) = (content / LINE, view.height() / LINE);
        let bar = list::bar(ui, d.id.with("bar"), track, all, shown, &mut line);
        if bar.changed {
            *scroll = (line * LINE).clamp(0.0, over).round();
        }
    }
    let mut inside = ui.new_child(UiBuilder::new().max_rect(view));
    inside.set_clip_rect(view.intersect(full));
    let place = Rect::from_min_max(pos2(x, view.min.y - *scroll), pos2(x + across, view.max.y));
    // What the keys reach is brought into view once: it may be scrolled away again after.
    let focus = ctx.memory(|m| m.focused());
    let moved = ctx.data_mut(|m| {
        let id = d.id.with("focus");
        let last = m.get_temp::<Option<Id>>(id);
        m.insert_temp(id, focus);
        last != Some(focus)
    });
    if let Some(at) = words.draw(&mut inside, place).filter(|_| keys && moved) {
        let above = view.min.y - (at.min.y - 3.0);
        let below = at.max.y + 3.0 - view.max.y;
        let by = if above > 0.0 { -above } else { below.max(0.0) };
        let to = (*scroll + by).clamp(0.0, over).round();
        if to != *scroll {
            *scroll = to;
            ctx.request_repaint();
        }
    }

    // The buttons: they stay when the words scroll.
    let place = |n: f32| {
        let top = r.min.y + HEAD + n * (BUTTON.1 + 8.0);
        Rect::from_min_size(
            pos2(r.max.x - PAD - button_w, top),
            vec2(button_w, BUTTON.1),
        )
    };
    let go = press(ui, place(0.0), d.id.with("do"), d.button, true, d.on);
    let cancel = press(ui, place(1.0), d.id.with("cancel"), "Cancel", false, true);
    let cross = close(ui, strip, d.id.with("close"));
    // The keys and a screen reader press what they are on, which is said first; a click only what is
    // under it.
    let clicks = !(unread && ctx.input(|i| i.pointer.any_released()));
    if go && clicks {
        pressed = Some(Pressed::Do);
    }
    if (clicks && (cancel || cross)) || ctx.input(|i| i.key_pressed(Key::Escape)) {
        pressed = Some(Pressed::Cancel);
    }
    if unread {
        // Over everything in the box: what is under it takes no click either.
        ui.interact(r, d.id.with("unread"), Sense::CLICK);
    }
    // The keys are in the box from its first frame on, and never nowhere.
    if opening || ctx.memory(|m| m.focused()).is_none() {
        let start = words.start().unwrap_or(dialog.id);
        ctx.memory_mut(|m| m.request_focus(start));
    }
    pressed
}

/// One of the box's buttons; whether it was pressed.
fn press(ui: &Ui, r: Rect, id: Id, label: &str, primary: bool, on: bool) -> bool {
    let t = theme::get();
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, on, label));
    let (bg, fg, border) = match (on, primary, resp.hovered()) {
        (false, _, _) => (t.action_off_bg, t.action_off_text, t.action_off_bg),
        (_, true, false) => (t.action, t.action_text, t.action),
        (_, true, true) => (t.action_hover, t.action_text, t.action_hover),
        (_, false, false) => (t.button_bg, t.text, t.button_border),
        (_, false, true) => (t.button_hover_bg, t.text, t.button_hover_border),
    };
    fill_px(ui, r, border);
    fill_px(ui, r.shrink(1.0), bg);
    let style = if primary { UI_BOLD } else { UI };
    let label = cut(ui, label, style, r.width() - 12.0);
    text::draw_centered(ui, r.center().x, r.min.y + 8.0, &label, style, fg, bg);
    if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
        list::focus_mark(ui, r.shrink(3.0), fg);
    }
    on && resp.clicked()
}

/// The cross in the strip, which cancels too. Not a stop for Tab: Cancel and Escape are there.
fn close(ui: &Ui, strip: Rect, id: Id) -> bool {
    let t = theme::get();
    let b = Rect::from_min_size(pos2(strip.max.x - 44.0, strip.min.y), vec2(44.0, 20.0));
    let resp = ui.interact(b, id, Sense::CLICK);
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, "Close"));
    let bg = if resp.hovered() {
        t.close_hover
    } else {
        t.close
    };
    fill_px(ui, b, bg);
    let c = b.center();
    let line = Stroke::new(1.5, t.close_text);
    for (a, z) in [(-4.0, 4.0), (4.0, -4.0)] {
        ui.painter()
            .line_segment([c + vec2(-4.0, a), c + vec2(4.0, z)], line);
    }
    resp.clicked()
}

// The words are drawn by Windows (text.rs).
#[cfg(all(test, windows))]
mod tests {
    use egui::{Context, Event, Modifiers, Pos2, RawInput};

    use super::*;

    fn frame(
        ctx: &Context,
        scroll: &mut f32,
        words: &[String],
        key: Option<Key>,
    ) -> Option<Pressed> {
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
        let d = Dialog {
            id: Id::unique("a-test's-box"),
            title: "Turn off Example?",
            description: &words.join("\n"),
            button: "Turn off",
            on: true,
        };
        let mut pressed = None;
        let mut out = ctx.run_ui(input, |ui| {
            pressed = show(ui, &d, scroll, &mut Plain(words));
        });
        out.textures_delta.clear();
        pressed
    }

    /// No click answers a question that nobody can have read: not the second one of a double-click, at
    /// any of its buttons, nor one that was held while the question changed. The keys do, as they are
    /// on nothing at first; and half a second later every click does.
    #[test]
    fn a_click_right_after_it_opens_presses_nothing() {
        let id = Id::unique("a-test's-box");
        let words = ["It no longer starts with Windows.".to_string()];
        let step = |ctx: &Context, title: &str, time: f64, click: Option<(Pos2, bool)>| {
            let events = click.map(|(pos, pressed)| {
                [
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]
            });
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
                time: Some(time),
                events: events.into_iter().flatten().collect(),
                ..Default::default()
            };
            let d = Dialog {
                id,
                title,
                description: "",
                button: "Turn off",
                on: true,
            };
            let mut pressed = None;
            let mut out = ctx.run_ui(input, |ui| {
                pressed = show(ui, &d, &mut 0.0, &mut Plain(&words));
            });
            out.textures_delta.clear();
            pressed
        };
        let one = "Turn off Example?";
        let place = |ctx: &Context, part: &str| {
            let part = ctx.read_response(id.with(part));
            part.expect("in the box").rect.center()
        };
        for (part, does) in [
            ("do", Pressed::Do),
            ("cancel", Pressed::Cancel),
            ("close", Pressed::Cancel),
        ] {
            let ctx = Context::default();
            for t in [1.0, 1.01, 1.02] {
                step(&ctx, one, t, None);
            }
            let at = place(&ctx, part);
            let click = |title, from: f64, to: f64| {
                step(&ctx, title, from, Some((at, true))).or(step(
                    &ctx,
                    title,
                    to,
                    Some((at, false)),
                ))
            };
            assert_eq!(click(one, 1.1, 1.15), None, "{part}: at once");
            assert_eq!(click(one, 1.4, 1.7), None, "{part}: held past its time");
            // The frame the box asks for itself, without which the buttons stay covered.
            step(&ctx, one, 1.75, None);
            assert_eq!(click(one, 2.0, 2.05), Some(does), "{part}: later");
            // It asks something else now.
            let two = "Turn off Another?";
            step(&ctx, two, 3.0, None);
            assert_eq!(
                step(&ctx, two, 3.1, Some((at, true))).or(step(&ctx, two, 3.2, Some((at, false)))),
                None,
                "{part}: changed"
            );
            // Pressed on the old question, let go on the new one.
            step(&ctx, two, 4.0, None);
            step(&ctx, two, 4.1, Some((at, true)));
            step(&ctx, one, 4.2, None);
            step(&ctx, one, 4.9, None);
            assert_eq!(
                step(&ctx, one, 5.0, Some((at, false))),
                None,
                "{part}: held"
            );
        }
    }

    /// Plain words: Enter does nothing until Tab has reached the button; Escape cancels.
    #[test]
    fn enter_does_it_only_from_the_button() {
        let ctx = Context::default();
        let words = ["It no longer starts with Windows.".to_string()];
        let mut scroll = 0.0;
        let mut press = |key| {
            let pressed = frame(&ctx, &mut scroll, &words, key);
            pressed.or(frame(&ctx, &mut scroll, &words, None))
        };
        assert_eq!(press(None), None);
        assert_eq!(press(Some(Key::Enter)), None);
        assert_eq!(press(Some(Key::Tab)), None);
        assert_eq!(press(Some(Key::Enter)), Some(Pressed::Do));
        assert_eq!(press(Some(Key::Escape)), Some(Pressed::Cancel));
    }

    /// A screen reader is told the title as the box's name and all its words, the keys start on
    /// the box, and Tab goes from button to button and never out of it.
    #[test]
    fn a_reader_has_all_of_it_and_tab_stays_inside() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let words = ["One.".to_string(), "Two.".to_string()];
        let mut on = Vec::new();
        let mut frames = 0;
        let (none, back) = (Modifiers::NONE, Modifiers::SHIFT);
        let mut steps = vec![(None, none)];
        steps.extend([(Some(Key::Tab), none); 4]);
        steps.extend([(Some(Key::Tab), back); 4]);
        for (key, modifiers) in steps {
            let id = Id::unique("a-test's-box");
            let d = Dialog {
                id,
                title: "Turn off Example?",
                description: "One. Two.",
                button: "Turn off",
                on: true,
            };
            let events = key.map(|key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            });
            for events in [events.into_iter().collect(), Vec::new()] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    // The page behind it has a button too, and the bottom bar, drawn after it.
                    let other = |y: f32| {
                        let at = Rect::from_min_size(pos2(10.0, y), vec2(50.0, 20.0));
                        let r = ui.interact(at, Id::unique(("behind", y as i32)), Sense::click());
                        r.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, "Behind"));
                    };
                    other(10.0);
                    show(ui, &d, &mut 0.0, &mut Plain(&words));
                    other(700.0);
                });
                out.textures_delta.clear();
                // The first frame only lays the box out: it shows from the next one on.
                frames += 1;
                if frames == 1 {
                    continue;
                }
                let tree = out.platform_output.accesskit_update.expect("a tree");
                let boxes = tree.nodes.iter().filter(|(_, n)| n.role() == Role::Dialog);
                let boxes: Vec<_> = boxes.map(|(_, n)| n).collect();
                assert_eq!(boxes.len(), 1);
                assert_eq!(boxes[0].label(), Some("Turn off Example?"));
                assert_eq!(boxes[0].description(), Some("One. Two."));
                assert!(boxes[0].is_modal());
                // Each paragraph is a node in the box: older Windows has no description.
                let mut inside = boxes[0].children().to_vec();
                let mut at = 0;
                let mut said = Vec::new();
                // In the order a reader goes through them: the tree's own list has none.
                while let Some(id) = inside.get(at).copied() {
                    at += 1;
                    let node = tree.nodes.iter().find(|(i, _)| *i == id);
                    let node = &node.expect("a child's node").1;
                    inside.extend(node.children());
                    if node.role() == Role::Label {
                        said.extend(node.value());
                    }
                }
                assert_eq!(said, ["One.", "Two."]);
                let focus = tree.nodes.iter().find(|(i, _)| *i == tree.focus);
                let name = focus.and_then(|(_, n)| n.label()).unwrap_or_default();
                on.push(name.to_string());
            }
        }
        on.dedup();
        assert_eq!(
            on[..3],
            ["Turn off Example?", "Turn off", "Cancel"],
            "{on:?}"
        );
        assert!(on.len() >= 7, "Tab stood still: {on:?}");
        assert!(!on.contains(&"Behind".to_string()), "{on:?}");
    }

    /// Every word is there, in lines that end before the buttons.
    #[test]
    fn long_words_are_broken_and_none_is_lost() {
        let ctx = Context::default();
        let words = ["A sentence that goes on for some time. "
            .repeat(12)
            .trim()
            .to_string()];
        frame(&ctx, &mut 0.0, &words, None);
        text::take_drawn();
        frame(&ctx, &mut 0.0, &words, None);
        let drawn = text::take_drawn();
        let said: Vec<&str> = drawn.iter().map(|d| d.text.as_str()).collect();
        assert!(said.join(" ").contains(&words[0]), "{said:?}");
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            for d in drawn.iter().filter(|d| words[0].contains(d.text.as_str())) {
                let right = d.pos.x + text::width(ui, &d.text, d.style);
                assert!(
                    right < 504.0 + WIDTH / 2.0 - PAD - BUTTON.0,
                    "{d:?} ends at {right}"
                );
            }
        });
        out.textures_delta.clear();
    }

    /// Words that don't fit scroll: the bar is there and beside them, Page Down reaches the last
    /// line and Page Up the first. Words that fit have no bar.
    #[test]
    fn words_that_dont_fit_scroll_to_the_last_one() {
        let ctx = Context::default();
        let words: Vec<String> = (0..40).map(|n| format!("Line {n}.")).collect();
        let mut scroll = 0.0;
        let bar = Id::unique("a-test's-box").with("bar");
        for _ in 0..2 {
            frame(&ctx, &mut scroll, &words[..2], None);
        }
        assert!(ctx.read_response(bar).is_none(), "a bar for two lines");
        for _ in 0..2 {
            frame(&ctx, &mut scroll, &words, None);
        }
        let track = ctx.read_response(bar).expect("the bar").rect;
        let view = track.top()..track.bottom();
        let shown = |line: &str| {
            let drawn = text::take_drawn();
            let line = drawn.iter().rfind(|d| d.text == line).expect("the line");
            view.contains(&line.pos.y) && view.contains(&(line.pos.y + LINE - 4.0))
        };
        assert!(!shown("Line 39."));
        for _ in 0..5 {
            frame(&ctx, &mut scroll, &words, Some(Key::PageDown));
        }
        frame(&ctx, &mut scroll, &words, None);
        assert!(shown("Line 39."), "scrolled {scroll}");
        for _ in 0..5 {
            frame(&ctx, &mut scroll, &words, Some(Key::PageUp));
        }
        assert_eq!(scroll, 0.0);
    }

    /// A name of any length stays in the box and off the button, which grows with its words and
    /// then cuts them; a reader has all of both.
    #[test]
    fn a_long_title_and_button_stay_in_their_places() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let name = "Aprogramwithanamewithoutspaces".repeat(20);
        let title = format!("Turn off {name}?");
        for (title, button) in [
            (title.as_str(), "Clean 1,234,567,890 files"),
            ("Turn off Example?", title.as_str()),
        ] {
            let words = ["It no longer starts with Windows.".to_string()];
            let mut last = None;
            for _ in 0..2 {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
                    ..Default::default()
                };
                text::take_drawn();
                let d = Dialog {
                    id: Id::unique("a-test's-box"),
                    title,
                    description: "",
                    button,
                    on: true,
                };
                let mut wide = Vec::new();
                let mut out = ctx.run_ui(input, |ui| {
                    show(ui, &d, &mut 0.0, &mut Plain(&words));
                    let drawn = text::take_drawn();
                    wide = drawn
                        .iter()
                        .map(|d| (d.clone(), d.pos.x + text::width(ui, &d.text, d.style)))
                        .collect();
                });
                out.textures_delta.clear();
                last = Some((wide, out.platform_output.accesskit_update));
            }
            let (wide, tree) = last.expect("two frames");
            let tree = tree.expect("a tree");
            let place = |name: &str| {
                let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
                n.expect("its node").1.bounds().expect("its place")
            };
            let (whole, go) = (place(title), place(button));
            assert!(
                go.x1 <= whole.x1 - 8.0 && go.x0 >= whole.x0 + 300.0,
                "{go:?}"
            );
            let heads: Vec<_> = wide.iter().filter(|(d, _)| d.style == HEADING).collect();
            assert!((1..=TITLE_LINES).contains(&heads.len()), "{heads:?}");
            for (d, right) in &heads {
                assert!(*right <= go.x0 as f32 - 8.0, "{d:?} ends at {right}");
            }
            let label = wide
                .iter()
                .find(|(d, _)| d.style == UI_BOLD)
                .expect("a label");
            assert!(
                label.0.pos.x >= go.x0 as f32 && label.1 <= go.x1 as f32,
                "{label:?} in {go:?}"
            );
            let said = wide.iter().find(|(d, _)| d.text == words[0]);
            let under = heads.last().expect("a title").0.pos.y;
            assert!(said.expect("the words").0.pos.y > under + 14.0);
        }
    }

    /// The keys go back to what had them before the box, however it closes.
    #[test]
    fn the_keys_go_back_where_they_were() {
        for close in [Key::Escape, Key::Enter] {
            let ctx = Context::default();
            let opener = Id::unique("opener");
            let words = ["It no longer starts with Windows.".to_string()];
            let step = |key: Option<Key>, open: &mut bool| {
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
                let mut out = ctx.run_ui(input, |ui| {
                    let at = Rect::from_min_size(pos2(10.0, 10.0), vec2(50.0, 20.0));
                    ui.interact(at, opener, Sense::click());
                    let d = Dialog {
                        id: Id::unique("a-test's-box"),
                        title: "Turn off Example?",
                        description: "",
                        button: "Turn off",
                        on: true,
                    };
                    if *open && show(ui, &d, &mut 0.0, &mut Plain(&words)).is_some() {
                        *open = false;
                    }
                });
                out.textures_delta.clear();
                ctx.memory(|m| m.focused())
            };
            let mut open = false;
            step(None, &mut open);
            ctx.memory_mut(|m| m.request_focus(opener));
            assert_eq!(step(None, &mut open), Some(opener));
            open = true;
            step(None, &mut open);
            assert_ne!(step(None, &mut open), Some(opener));
            step(Some(Key::Tab), &mut open);
            step(Some(close), &mut open);
            step(None, &mut open);
            assert!(!open, "{close:?} didn't close it");
            assert_eq!(step(None, &mut open), Some(opener), "{close:?}");
        }
    }
}
