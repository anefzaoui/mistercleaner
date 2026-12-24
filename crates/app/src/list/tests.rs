//! The list's behaviour, run headless: every interaction a person has with a list (#112), each
//! sent as egui's input events, frame by frame, with no window.

use super::*;
use egui::{Context, PointerButton, RawInput};

/// Rows are 18 px high from y 10; the area is 200 x 190 with a 17 px bar at its right: ten rows
/// in view.
const ROW_H: f32 = 18.0;
const TOP: f32 = 10.0;

fn geo(show: BarShow) -> Geometry {
    Geometry {
        area: Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, TOP + 10.0 * ROW_H)),
        rows: Rect::from_min_max(pos2(0.0, TOP), pos2(200.0, TOP + 10.0 * ROW_H)),
        row_h: ROW_H,
        bar: Some((
            Rect::from_min_max(pos2(183.0, TOP), pos2(200.0, TOP + 10.0 * ROW_H)),
            show,
        )),
    }
}

/// The middle of row `i` (as shown, scrolled to `scroll`), at x.
fn at_row(i: usize, scroll: usize, x: f32) -> Pos2 {
    pos2(x, TOP + (i as f32 - scroll as f32) * ROW_H + ROW_H / 2.0)
}

/// A list of `n` rows, ids `0..n` unless reordered, run frame by frame.
struct Harness {
    ctx: Context,
    st: ListState,
    rows: Vec<usize>,
    levels: Vec<u8>,
    menu: Vec<Command>,
    take_keys: bool,
    bar: BarShow,
    /// The rows painted in the last frame.
    painted: Vec<RowView>,
    time: f64,
    /// A second control after the list, for Tab.
    other: Id,
    /// Frames without the list (its page isn't shown).
    hidden: bool,
    /// Where each row's own content ends (`RowView::ends_at`); none: the whole row. The rows of
    /// `wide` end at 150 instead (a longer name).
    ends: Option<f32>,
    wide: Vec<usize>,
    /// A text field after the list (this id), and a second list (its state) beside it.
    text: Option<Id>,
    second: Option<ListState>,
    /// What the last frame told screen readers, once AccessKit is on.
    update: Option<egui::accesskit::TreeUpdate>,
    /// How many focus marks the list itself drew in the last frame.
    marks: usize,
}

impl Harness {
    fn new(n: usize) -> Harness {
        Harness {
            ctx: Context::default(),
            st: ListState::default(),
            rows: (0..n).collect(),
            levels: Vec::new(),
            menu: vec![Command::Check, Command::Uncheck, Command::Copy],
            take_keys: false,
            bar: BarShow::WhenNeeded,
            painted: Vec::new(),
            time: 0.0,
            other: Id::unique("other control"),
            hidden: false,
            ends: None,
            wide: Vec::new(),
            text: None,
            second: None,
            update: None,
            marks: 0,
        }
    }

    fn id() -> Id {
        Id::unique("test list")
    }

    /// One frame with `events`, `dt` seconds after the last.
    fn frame_after(&mut self, dt: f64, mut events: Vec<Event>) -> Output {
        self.time += dt;
        // The keys held, as Windows reports them before the events.
        events.insert(0, Event::ModifiersChanged(held(&events)));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut result = Output::default();
        let mut painted = Vec::new();
        let (rows, levels, menu, take_keys, bar, other) = (
            self.rows.clone(),
            self.levels.clone(),
            self.menu.clone(),
            self.take_keys,
            self.bar,
            self.other,
        );
        let st = &mut self.st;
        let hidden = self.hidden;
        let (ends, text) = (self.ends, self.text);
        let wide = self.wide.clone();
        let second = &mut self.second;
        let mut out = self.ctx.run_ui(input, |ui| {
            if hidden {
                return;
            }
            let list = List {
                id: Harness::id(),
                label: "test list",
                geo: geo(bar),
                rows: &rows,
                levels: &levels,
                // A 12 px box, 2 px in from each row's left edge.
                check_box: &|_, r: Rect| {
                    Some(Rect::from_min_size(
                        r.min + vec2(2.0, 3.0),
                        vec2(12.0, 12.0),
                    ))
                },
                checked: &|id| Some(id % 2 == 0),
                name: &|id| ["apple", "banana", "cherry", "apricot"][id % 4].to_string(),
                menu: &menu,
                take_keys,
            };
            result = show(ui, st, &list, |ui, v| {
                if let Some(x) = ends {
                    v.ends_at(ui, if wide.contains(&v.id) { 150.0 } else { x });
                }
                painted.push(*v)
            });
            if let Some(id) = text {
                let mut s = String::new();
                ui.put(
                    Rect::from_min_size(pos2(100.0, 250.0), vec2(80.0, 20.0)),
                    egui::TextEdit::singleline(&mut s).id(id),
                );
            }
            if let Some(st2) = second {
                let g2 = Geometry {
                    area: Rect::from_min_max(pos2(210.0, 0.0), pos2(390.0, 100.0)),
                    rows: Rect::from_min_max(pos2(210.0, 0.0), pos2(390.0, 100.0)),
                    row_h: ROW_H,
                    bar: None,
                };
                let rows2 = [0, 1, 2];
                let list2 = List {
                    id: Id::unique("second list"),
                    label: "second list",
                    geo: g2,
                    rows: &rows2,
                    levels: &[],
                    check_box: &|_, _| None,
                    checked: &|_| None,
                    name: &|_| String::new(),
                    menu: &[],
                    take_keys: false,
                };
                show(ui, st2, &list2, |_, _| {});
            }
            // Another control below the list, for the keyboard's Tab.
            ui.interact(
                Rect::from_min_size(pos2(0.0, 250.0), vec2(80.0, 20.0)),
                other,
                Sense::click(),
            );
        });
        out.textures_delta.clear();
        self.painted = painted;
        self.marks = marks(&out.shapes).len();
        self.update = out.platform_output.accesskit_update.take();
        result
    }

    fn frame(&mut self, events: Vec<Event>) -> Output {
        self.frame_after(1.0 / 60.0, events)
    }

    fn press(&mut self, p: Pos2, button: PointerButton, modifiers: Modifiers) -> Output {
        self.frame(vec![
            Event::PointerMoved(p),
            Event::PointerButton {
                pos: p,
                button,
                pressed: true,
                modifiers,
            },
        ])
    }

    fn release(&mut self, p: Pos2, button: PointerButton, modifiers: Modifiers) -> Output {
        self.frame(vec![Event::PointerButton {
            pos: p,
            button,
            pressed: false,
            modifiers,
        }])
    }

    /// A click at `p` with `modifiers`: what the release frame gave, and the press's too.
    fn click_with(&mut self, p: Pos2, modifiers: Modifiers) -> Output {
        self.frame(vec![Event::PointerMoved(p)]);
        let pressed = self.press(p, PointerButton::Primary, modifiers);
        let released = self.release(p, PointerButton::Primary, modifiers);
        merge(pressed, released)
    }

    fn click(&mut self, p: Pos2) -> Output {
        self.click_with(p, Modifiers::NONE)
    }

    fn right_click(&mut self, p: Pos2) -> Output {
        self.frame(vec![Event::PointerMoved(p)]);
        let pressed = self.press(p, PointerButton::Secondary, Modifiers::NONE);
        let released = self.release(p, PointerButton::Secondary, Modifiers::NONE);
        merge(pressed, released)
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) -> Output {
        let out = self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }]);
        out
    }

    fn key(&mut self, key: Key) -> Output {
        self.key_with(key, Modifiers::NONE)
    }

    fn selected(&self) -> Vec<usize> {
        self.st.sel.ids_in(&self.rows)
    }

    fn has_keys(&self) -> bool {
        self.ctx.memory(|m| m.has_focus(Harness::id()))
    }
}

/// The modifier keys held during `events`: those of its first key or button.
fn held(events: &[Event]) -> Modifiers {
    events
        .iter()
        .find_map(|e| match e {
            Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn merge(a: Output, b: Output) -> Output {
    Output {
        box_clicked: a.box_clicked.or(b.box_clicked),
        space: a.space.or(b.space),
        command: a.command.or(b.command),
        copy: a.copy.or(b.copy),
        tip: b.tip.or(a.tip),
    }
}

const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;

fn ctrl_shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::COMMAND
    }
}

#[test]
fn a_click_on_a_name_selects_the_row_and_ticks_nothing() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    let out = h.click(at_row(2, 0, 80.0));
    assert_eq!(h.selected(), [2]);
    assert_eq!(out, Output::default(), "nothing ticked");
    assert!(h.has_keys(), "the click gave the list the keys");
}

#[test]
fn only_the_check_box_ticks_and_the_selection_stays() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    let out = h.click(at_row(3, 0, 8.0));
    assert_eq!(out.box_clicked, Some(3));
    assert_eq!(h.selected(), [1], "the box doesn't select");
    assert_eq!(h.st.sel.focus(), Some(3), "the focus moves to it");
}

#[test]
fn ctrl_shift_and_ctrl_shift_clicks_extend_the_selection() {
    let mut h = Harness::new(8);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.click_with(at_row(3, 0, 80.0), CTRL);
    assert_eq!(h.selected(), [1, 3]);
    h.click_with(at_row(5, 0, 80.0), SHIFT);
    assert_eq!(
        h.selected(),
        [3, 4, 5],
        "Shift from the anchor, the last Ctrl+click"
    );
    h.click(at_row(0, 0, 80.0));
    h.click_with(at_row(6, 0, 80.0), CTRL);
    h.click_with(at_row(7, 0, 80.0), ctrl_shift());
    assert_eq!(h.selected(), [0, 6, 7], "Ctrl+Shift adds the range");
    h.click_with(at_row(0, 0, 80.0), CTRL);
    assert_eq!(h.selected(), [6, 7], "Ctrl+click takes a row out");
}

#[test]
fn a_click_on_blank_space_clears_the_selection() {
    let mut h = Harness::new(3);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.click(at_row(6, 0, 80.0));
    assert!(h.selected().is_empty());
}

#[test]
fn the_arrows_home_end_and_the_page_keys_move_the_selection() {
    let mut h = Harness::new(30);
    h.frame(vec![]);
    h.click(at_row(2, 0, 80.0));
    h.key(Key::ArrowDown);
    assert_eq!(h.selected(), [3]);
    h.key(Key::ArrowUp);
    h.key(Key::ArrowUp);
    assert_eq!(h.selected(), [1]);
    h.key_with(Key::ArrowDown, SHIFT);
    h.key_with(Key::ArrowDown, SHIFT);
    assert_eq!(h.selected(), [1, 2, 3], "Shift extends from the anchor");
    h.key_with(Key::ArrowDown, CTRL);
    assert_eq!(h.selected(), [1, 2, 3], "Ctrl moves the focus only");
    assert_eq!(h.st.sel.focus(), Some(4));
    // Page Down: first to the last row in view, then a page on.
    h.key(Key::PageDown);
    assert_eq!(h.selected(), [9]);
    h.key(Key::PageDown);
    assert_eq!(h.selected(), [19]);
    h.key(Key::PageUp);
    assert_eq!(h.selected(), [10], "the first row in view");
    h.key(Key::End);
    assert_eq!(h.selected(), [29]);
    h.key_with(Key::Home, SHIFT);
    assert_eq!(h.selected().len(), 30);
    h.key(Key::Home);
    assert_eq!(h.selected(), [0]);
    h.key(Key::ArrowUp);
    assert_eq!(h.selected(), [0], "no further than the first row");
}

#[test]
fn the_keys_keep_the_focused_row_in_view() {
    let mut h = Harness::new(30);
    h.frame(vec![]);
    h.click(at_row(0, 0, 80.0));
    h.key(Key::End);
    h.frame(vec![]);
    assert_eq!(h.st.scroll, 20, "the last row at the bottom");
    assert!(h.painted.iter().any(|r| r.id == 29));
    h.key(Key::Home);
    assert_eq!(h.st.scroll, 0);
    for _ in 0..10 {
        h.key(Key::ArrowDown);
    }
    assert_eq!(h.st.scroll, 1, "one row on, as the focus left the page");
}

#[test]
fn ctrl_a_selects_all() {
    let mut h = Harness::new(6);
    h.frame(vec![]);
    h.click(at_row(2, 0, 80.0));
    h.key_with(Key::A, CTRL);
    assert_eq!(h.selected(), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn space_ticks_the_selected_rows_and_ctrl_space_selects() {
    let mut h = Harness::new(6);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.click_with(at_row(4, 0, 80.0), CTRL);
    let out = h.key(Key::Space);
    assert_eq!(out.space, Some(vec![1, 4]));
    assert_eq!(h.selected(), [1, 4], "Space doesn't change the selection");
    // Ctrl+Space puts the focused row in or out.
    h.key_with(Key::Space, CTRL);
    assert_eq!(h.selected(), [1]);
    h.key_with(Key::Space, CTRL);
    assert_eq!(h.selected(), [1, 4]);
    // Nothing selected: the focused row.
    h.click_with(at_row(1, 0, 80.0), CTRL);
    h.click_with(at_row(4, 0, 80.0), CTRL);
    assert!(h.selected().is_empty());
    assert_eq!(h.key(Key::Space).space, Some(vec![4]));
}

#[test]
fn left_and_right_move_between_a_heading_and_its_rows() {
    let mut h = Harness::new(6);
    h.levels = vec![0, 1, 1, 0, 1, 1];
    h.frame(vec![]);
    h.click(at_row(5, 0, 80.0));
    h.key(Key::ArrowLeft);
    assert_eq!(h.selected(), [3], "to its heading");
    h.key(Key::ArrowLeft);
    assert_eq!(h.selected(), [3], "a heading has none above it");
    h.key(Key::ArrowRight);
    assert_eq!(h.selected(), [4], "to the heading's first row");
    h.key(Key::ArrowRight);
    assert_eq!(h.selected(), [4], "a row has none below it");
}

#[test]
fn typing_selects_the_next_name_starting_with_it() {
    let mut h = Harness::new(8);
    h.frame(vec![]);
    h.click(at_row(0, 0, 80.0));
    let text = |s: &str| Event::Text(s.into());
    h.frame(vec![text("c")]);
    assert_eq!(h.selected(), [2], "cherry");
    h.frame(vec![text("a")]);
    // "ca" matches nothing: the selection stays.
    assert_eq!(h.selected(), [2]);
    h.frame_after(2.0, vec![text("a")]);
    assert_eq!(
        h.selected(),
        [3],
        "a second later, a new search from the focus: apricot"
    );
    h.frame_after(0.1, vec![text("a")]);
    assert_eq!(h.selected(), [4], "the same letter again: the next one");
}

#[test]
fn the_wheel_scrolls_by_windows_lines_per_notch() {
    let notch = |dy: f32, unit| Event::MouseWheel {
        unit,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    let line = egui::MouseWheelUnit::Line;
    assert_eq!(wheel_rows(&[notch(-1.0, line)], Some(3.0), 10, ROW_H), 3.0);
    assert_eq!(wheel_rows(&[notch(1.0, line)], Some(5.0), 10, ROW_H), -5.0);
    assert_eq!(
        wheel_rows(&[notch(-1.0, line)], None, 10, ROW_H),
        10.0,
        "a screen"
    );
    let page = egui::MouseWheelUnit::Page;
    assert_eq!(wheel_rows(&[notch(-1.0, page)], Some(3.0), 10, ROW_H), 10.0);
    let point = egui::MouseWheelUnit::Point;
    assert_eq!(
        wheel_rows(&[notch(-36.0, point)], Some(3.0), 10, ROW_H),
        2.0
    );
    let ctrl = Event::MouseWheel {
        unit: line,
        delta: vec2(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: CTRL,
    };
    assert_eq!(
        wheel_rows(&[ctrl], Some(3.0), 10, ROW_H),
        0.0,
        "Ctrl zooms, not this"
    );

    // In the list: over a row, as this PC's Windows is set.
    let mut h = Harness::new(100);
    h.frame(vec![Event::PointerMoved(at_row(4, 0, 80.0))]);
    h.frame(vec![notch(-1.0, line)]);
    let expected = super::wheel_lines().map_or(10, |l| l as usize);
    assert_eq!(h.st.scroll, expected);
    h.frame(vec![notch(1.0, line)]);
    assert_eq!(h.st.scroll, 0);
    // Over its bar too.
    h.frame(vec![Event::PointerMoved(pos2(190.0, 100.0))]);
    h.frame(vec![notch(-1.0, line)]);
    assert_eq!(h.st.scroll, expected);
    // Not elsewhere.
    h.frame(vec![Event::PointerMoved(pos2(300.0, 100.0))]);
    h.frame(vec![notch(-1.0, line)]);
    assert_eq!(h.st.scroll, expected);
}

#[test]
fn the_scroll_bar_shows_only_when_the_rows_dont_fit() {
    let mut h = Harness::new(10);
    h.frame(vec![]);
    assert_eq!(h.painted[0].rect.right(), 200.0, "ten rows fit: no bar");
    let mut h = Harness::new(11);
    h.frame(vec![]);
    assert_eq!(
        h.painted[0].rect.right(),
        183.0,
        "eleven don't: the rows end at the bar"
    );
    let mut h = Harness::new(3);
    h.bar = BarShow::Always;
    h.frame(vec![]);
    assert_eq!(
        h.painted[0].rect.right(),
        200.0,
        "a bar beside the rows takes nothing"
    );
}

#[test]
fn the_thumb_drags() {
    let mut h = Harness::new(100);
    h.frame(vec![]);
    // The band is 180 px: 146 px between the arrows, a thumb of 14 px at the top.
    let grab = pos2(190.0, TOP + 17.0 + 5.0);
    h.frame(vec![Event::PointerMoved(grab)]);
    h.press(grab, PointerButton::Primary, Modifiers::NONE);
    // Half of the room the thumb moves in: half of the 90 rows it can scroll.
    let to = grab + vec2(0.0, (146.0 - 14.0) / 2.0);
    h.frame(vec![Event::PointerMoved(to)]);
    h.frame(vec![]);
    assert_eq!(h.st.scroll, 45);
    h.release(to, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.st.scroll, 45);
    assert!(h.has_keys(), "a press on the bar gives the list the keys");
}

#[test]
fn a_click_on_the_track_pages() {
    let mut h = Harness::new(100);
    h.frame(vec![]);
    let below_thumb = pos2(190.0, TOP + 150.0);
    h.click(below_thumb);
    assert_eq!(h.st.scroll, 10, "a page of ten rows");
    let above_thumb = pos2(190.0, TOP + 20.0);
    h.click(above_thumb);
    assert_eq!(h.st.scroll, 0);
}

#[test]
fn the_arrows_step_and_repeat_while_held() {
    let mut h = Harness::new(100);
    h.frame(vec![]);
    let down = pos2(190.0, TOP + 180.0 - 8.0);
    h.click(down);
    assert_eq!(h.st.scroll, 1);
    let up = pos2(190.0, TOP + 8.0);
    h.click(up);
    assert_eq!(h.st.scroll, 0);
    // Held: once at the press, again after 0.4 s, then every 50 ms.
    h.frame(vec![Event::PointerMoved(down)]);
    h.press(down, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.st.scroll, 1);
    h.frame_after(0.2, vec![]);
    assert_eq!(h.st.scroll, 1, "not yet");
    h.frame_after(0.25, vec![]);
    assert_eq!(h.st.scroll, 2);
    h.frame_after(0.05, vec![]);
    assert_eq!(h.st.scroll, 3);
    h.release(down, PointerButton::Primary, Modifiers::NONE);
    h.frame_after(0.5, vec![]);
    assert_eq!(h.st.scroll, 3, "let go: it stops");
}

#[test]
fn a_right_click_opens_the_menu_on_the_selection() {
    let mut h = Harness::new(6);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.click_with(at_row(2, 0, 80.0), SHIFT);
    // Inside the selection: it stays.
    h.right_click(at_row(2, 0, 80.0));
    assert_eq!(h.selected(), [1, 2]);
    assert!(h.st.menu_open());
    h.frame(vec![]);
    let menu = h.st.menu_rect().expect("drawn");
    // The second item: Uncheck.
    let item = pos2(menu.left() + 30.0, menu.top() + 2.0 + 22.0 + 11.0);
    let out = h.click(item);
    assert_eq!(out.command, Some((Command::Uncheck, vec![1, 2])));
    assert!(!h.st.menu_open());
    // Outside the selection: that row alone.
    h.right_click(at_row(4, 0, 80.0));
    assert_eq!(h.selected(), [4]);
    // A press elsewhere closes it and does nothing more.
    let out = h.click(at_row(0, 0, 80.0));
    assert!(!h.st.menu_open());
    assert_eq!(
        h.selected(),
        [4],
        "the press that closed the menu selects nothing"
    );
    assert_eq!(out, Output::default());
}

#[test]
fn the_menu_key_opens_the_menu_and_its_keys_pick() {
    let mut h = Harness::new(6);
    h.frame(vec![]);
    h.click(at_row(3, 0, 80.0));
    h.key_with(Key::F10, SHIFT);
    assert!(h.st.menu_open());
    // Opened by the keys: its first item is lit; Down to the second, Enter picks it.
    h.key(Key::ArrowDown);
    assert_eq!(
        h.selected(),
        [3],
        "the list's keys wait while the menu is open"
    );
    let out = h.key(Key::Enter);
    assert_eq!(out.command, Some((Command::Uncheck, vec![3])));
    // The Menu key, then Escape.
    h.key(Key::Menu);
    assert!(h.st.menu_open());
    h.key(Key::Escape);
    assert!(!h.st.menu_open());
    assert!(
        h.has_keys(),
        "Escape closes the menu, the list keeps the keys"
    );
}

/// The menu is told as one, its items by name, and a reader follows the lit item while the keys
/// stay with the list. Tab closes it: left open, it would take the next control's keys.
#[test]
fn the_menu_is_told_as_a_menu_and_tab_leaves_it() {
    use egui::accesskit::Role;
    let mut h = Harness::new(6);
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.click(at_row(3, 0, 80.0));
    h.key_with(Key::F10, SHIFT);
    h.key(Key::ArrowDown);
    h.frame(vec![]);
    let all = nodes(&h);
    let menu = all.values().find(|n| n.role() == Role::Menu).expect("menu");
    let items: Vec<_> = menu.children().iter().map(|id| &all[id]).collect();
    assert!(items.iter().all(|n| n.role() == Role::MenuItem));
    let names: Vec<_> = items.iter().filter_map(|n| n.label()).collect();
    let all_of_it = [Command::Check, Command::Uncheck, Command::Copy].map(|c| c.label());
    assert_eq!(names, all_of_it);
    let focus = h.update.as_ref().unwrap().focus;
    assert_eq!(all[&focus].label(), Some(Command::Uncheck.label()));
    assert!(h.has_keys(), "the keys stay with the list");
    h.key(Key::Tab);
    assert!(!h.st.menu_open(), "Tab goes on, and the menu is gone");
}

/// The keys are in a list with no row to mark: the mark is around the rows' place.
#[test]
fn a_list_with_the_keys_and_no_row_has_a_mark_of_its_own() {
    let mut h = Harness::new(0);
    h.take_keys = true;
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.key(Key::ArrowDown);
    assert!(h.has_keys() && h.painted.is_empty());
    assert!(h.marks > 0, "nothing shows where the keys are");
}

#[test]
fn copy_gives_the_selected_rows_in_the_order_shown() {
    let mut h = Harness::new(5);
    // Shown in another order (sorted): ids 4, 2, 0, 3, 1.
    h.rows = vec![4, 2, 0, 3, 1];
    h.frame(vec![]);
    h.click(at_row(3, 0, 80.0));
    h.click_with(at_row(1, 0, 80.0), CTRL);
    let out = h.frame(vec![Event::Copy]);
    assert_eq!(out.copy, Some(vec![2, 3]));
    // The menu's Copy too.
    h.right_click(at_row(1, 0, 80.0));
    h.frame(vec![]);
    let menu = h.st.menu_rect().unwrap();
    let out = h.click(pos2(
        menu.left() + 30.0,
        menu.top() + 2.0 + 2.0 * 22.0 + 11.0,
    ));
    assert_eq!(out.copy, Some(vec![2, 3]));
    assert_eq!(
        copy_text(&[2, 3], |id| vec![
            format!("row {id}"),
            format!("{} KB", id * 10)
        ]),
        "row 2\t20 KB\r\nrow 3\t30 KB"
    );
    // A list without Copy in its menu copies nothing.
    h.menu = vec![Command::Check];
    assert_eq!(h.frame(vec![Event::Copy]).copy, None);
}

#[test]
fn tab_moves_the_keys_out_of_the_list_and_back() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    assert!(h.has_keys());
    // The arrows stay in the list.
    h.key(Key::ArrowDown);
    assert!(h.has_keys());
    h.key(Key::Tab);
    h.frame(vec![]);
    assert!(!h.has_keys(), "Tab moved on");
    assert!(h.ctx.memory(|m| m.has_focus(h.other)));
    h.key(Key::ArrowDown);
    assert_eq!(h.selected(), [2], "without the keys, the list doesn't move");
    h.key_with(Key::Tab, SHIFT);
    h.frame(vec![]);
    assert!(h.has_keys(), "Shift+Tab came back");
    // A press elsewhere takes the keys away; the selection stays, in the quieter colour.
    h.click(pos2(300.0, 280.0));
    assert!(!h.has_keys());
    assert!(h.painted.iter().any(|r| r.selected && !r.active));
}

#[test]
fn the_main_list_takes_the_keys_when_its_page_opens() {
    let mut h = Harness::new(5);
    h.take_keys = true;
    h.frame(vec![]);
    assert!(h.has_keys());
    h.click(pos2(300.0, 280.0));
    assert!(!h.has_keys());
    h.frame(vec![]);
    assert!(
        !h.has_keys(),
        "drawn every frame: it doesn't take them back"
    );
    // Not drawn for a while (another page), then shown again.
    h.hidden = true;
    h.frame(vec![]);
    h.frame(vec![]);
    h.hidden = false;
    h.frame(vec![]);
    assert!(h.has_keys());
}

#[test]
fn the_focus_mark_shows_once_the_keys_are_used() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.frame(vec![]);
    assert!(h.painted.iter().all(|r| !r.caret), "a click: no mark");
    h.key(Key::ArrowDown);
    let caret: Vec<usize> = h.painted.iter().filter(|r| r.caret).map(|r| r.id).collect();
    assert_eq!(caret, [2]);
    h.click(at_row(3, 0, 80.0));
    assert!(h.painted.iter().all(|r| !r.caret), "the mouse again: gone");
}

#[test]
fn the_row_under_the_pointer_is_lit() {
    let mut h = Harness::new(5);
    h.frame(vec![Event::PointerMoved(at_row(3, 0, 80.0))]);
    h.frame(vec![]);
    let lit: Vec<usize> = h
        .painted
        .iter()
        .filter(|r| r.hovered)
        .map(|r| r.id)
        .collect();
    assert_eq!(lit, [3]);
    h.frame(vec![Event::PointerMoved(pos2(300.0, 280.0))]);
    assert!(h.painted.iter().all(|r| !r.hovered));
}

#[test]
fn a_rows_colours_follow_its_state() {
    let t = theme::get();
    let row = |selected, active, hovered| RowView {
        list: Harness::id(),
        id: 0,
        rect: Rect::ZERO,
        selected,
        active,
        hovered,
        caret: false,
    };
    let (fg, bg) = (Color32::BLACK, Color32::WHITE);
    assert_eq!(row(false, true, false).colors(fg, bg), (fg, bg));
    assert_eq!(
        row(true, true, false).colors(fg, bg),
        (t.select_text, t.select)
    );
    assert_eq!(
        row(true, false, true).colors(fg, bg),
        (t.select_off_text, t.select_off)
    );
    assert_eq!(row(false, false, true).colors(fg, bg), (fg, t.row_hover));
    // The pointer's edge: on a hovered row only, not a selected one nor one with the focus mark.
    assert!(row(false, false, true).edged());
    assert!(!row(false, false, false).edged());
    assert!(!row(true, true, true).edged());
    assert!(
        !RowView {
            caret: true,
            ..row(false, true, true)
        }
        .edged()
    );
}

// ---- screen readers ----------------------------------------------------------------------------

/// A screen reader's request: `action` on node `target`.
fn ask(target: Id, action: egui::accesskit::Action) -> Event {
    Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: target.accesskit_id(),
        data: None,
    })
}

/// The nodes of the last frame's tree update, by id.
fn nodes(h: &Harness) -> std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node> {
    h.update
        .as_ref()
        .expect("AccessKit is on")
        .nodes
        .iter()
        .cloned()
        .collect()
}

#[test]
fn screen_readers_read_the_list_its_rows_and_the_focused_row() {
    use egui::accesskit::{Action, Role, Toggled};
    let mut h = Harness::new(3);
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.frame(vec![]);
    let all = nodes(&h);
    let list = &all[&Harness::id().accesskit_id()];
    assert_eq!(list.role(), Role::ListBox);
    assert_eq!(list.label(), Some("test list"));
    assert_eq!(list.size_of_set(), Some(3));
    assert!(list.is_multiselectable() && list.supports_action(Action::Focus));
    let row = |i: usize| &all[&access::row_id(Harness::id(), i).accesskit_id()];
    for i in 0..3 {
        let r = row(i);
        assert_eq!(r.role(), Role::ListBoxOption);
        assert_eq!(
            r.label(),
            Some(["apple, checked", "banana, not checked", "cherry, checked"][i]),
            "its name, and its box, which Windows tells no other way beside the selection"
        );
        assert_eq!(r.is_selected(), Some(i == 1), "selected or not");
        assert_eq!(r.position_in_set(), Some(i));
        assert_eq!(r.size_of_set(), Some(3));
        assert_eq!(
            r.toggled(),
            Some(Toggled::from(i % 2 == 0)),
            "its check box"
        );
        assert!(r.supports_action(Action::Focus) && r.supports_action(Action::Click));
        assert!(r.bounds().is_some(), "where it is");
        // Under the list (through the rows' own unnamed container, which readers pass over).
        let id = access::row_id(Harness::id(), i).accesskit_id();
        let holder = all
            .iter()
            .find(|(_, n)| n.children().contains(&id))
            .expect("a parent");
        assert!(
            *holder.0 == Harness::id().accesskit_id()
                || (holder.1.label().is_none() && list.children().contains(holder.0)),
            "the row is the list's"
        );
    }
    // The list has the keys: the reader's focus is the list, the focused row its active one.
    let u = h.update.as_ref().unwrap();
    assert_eq!(u.focus, Harness::id().accesskit_id());
    assert_eq!(
        list.active_descendant(),
        Some(access::row_id(Harness::id(), 1).accesskit_id())
    );
    // The keys move it.
    h.key(Key::ArrowDown);
    h.frame(vec![]);
    let all = nodes(&h);
    assert_eq!(
        all[&Harness::id().accesskit_id()].active_descendant(),
        Some(access::row_id(Harness::id(), 2).accesskit_id())
    );
    // Another control has the keys: no row is told as focused.
    h.ctx.memory_mut(|m| m.request_focus(h.other));
    h.frame(vec![]);
    let all = nodes(&h);
    assert_eq!(all[&Harness::id().accesskit_id()].active_descendant(), None);
}

#[test]
fn a_screen_reader_focuses_selects_and_scrolls_to_rows() {
    use egui::accesskit::Action;
    let mut h = Harness::new(30);
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.click(at_row(1, 0, 80.0));
    h.ctx.memory_mut(|m| m.request_focus(h.other));
    h.frame(vec![]);
    let row = |i: usize| access::row_id(Harness::id(), i);
    // Its focus on a row: that row alone selected, and the list has the keys.
    h.frame(vec![ask(row(4), Action::Focus)]);
    assert_eq!(h.selected(), [4]);
    assert!(h.has_keys());
    // Its click (UI Automation's Select): selected, the keys stay where they are.
    h.ctx.memory_mut(|m| m.request_focus(h.other));
    h.frame(vec![]);
    h.frame(vec![ask(row(6), Action::Click)]);
    assert_eq!(h.selected(), [6]);
    assert!(!h.has_keys());
    // Its focus on the list: the list takes the keys.
    h.frame(vec![ask(Harness::id(), Action::Focus)]);
    assert!(h.has_keys());
    // A row out of view, scrolled into view.
    assert_eq!(h.st.scroll, 0);
    h.frame(vec![ask(row(25), Action::ScrollIntoView)]);
    h.frame(vec![]);
    assert!(h.st.scroll <= 25 && 25 < h.st.scroll + 10, "row 25 in view");
    assert_eq!(h.selected(), [6], "scrolling selects nothing");
    // Rows out of view are there too.
    let all = nodes(&h);
    assert!(all.contains_key(&row(0).accesskit_id()));
    assert!(all.contains_key(&row(29).accesskit_id()));
}

/// The focused row is told as the list's active one only while it is there for screen readers
/// (within reach of the view): scrolled far from it, the list points to no row that isn't there.
#[test]
fn the_active_row_told_is_one_screen_readers_can_reach() {
    let mut h = Harness::new(1000);
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.click(at_row(0, 0, 80.0));
    let first = access::row_id(Harness::id(), 0).accesskit_id();
    let active = |h: &Harness| nodes(h)[&Harness::id().accesskit_id()].active_descendant();
    h.frame(vec![]);
    assert_eq!(active(&h), Some(first));
    h.st.scroll = 900;
    h.frame(vec![]);
    let all = nodes(&h);
    assert!(!all.contains_key(&first), "row 0 is out of reach");
    assert_eq!(active(&h), None);
    h.st.scroll = 0;
    h.frame(vec![]);
    assert_eq!(active(&h), Some(first));
}

/// A tree whose levels run short of its rows (a page still filling them) is told without harm.
#[test]
fn a_tree_with_fewer_levels_than_rows_is_told_without_harm() {
    let mut h = Harness::new(3);
    h.levels = vec![0, 1];
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.frame(vec![]);
    let all = nodes(&h);
    let last = &all[&access::row_id(Harness::id(), 2).accesskit_id()];
    assert_eq!(last.position_in_set(), Some(2));
}

#[test]
fn a_tree_is_told_as_a_tree_with_levels_and_places_among_siblings() {
    use egui::accesskit::Role;
    let mut h = Harness::new(5);
    h.levels = vec![0, 1, 1, 0, 1];
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.frame(vec![]);
    let all = nodes(&h);
    assert_eq!(all[&Harness::id().accesskit_id()].role(), Role::Tree);
    let row = |i: usize| &all[&access::row_id(Harness::id(), i).accesskit_id()];
    let told: Vec<_> = (0..5)
        .map(|i| {
            let r = row(i);
            (r.role(), r.level(), r.position_in_set(), r.size_of_set())
        })
        .collect();
    assert_eq!(
        told,
        [
            (Role::TreeItem, Some(1), Some(0), Some(2)),
            (Role::TreeItem, Some(2), Some(0), Some(2)),
            (Role::TreeItem, Some(2), Some(1), Some(2)),
            (Role::TreeItem, Some(1), Some(1), Some(2)),
            (Role::TreeItem, Some(2), Some(0), Some(1)),
        ]
    );
}

/// The rows' places on the screen, at display scales other than 100 % too: as a reader works them
/// out, each node's bounds through the transforms of the nodes above it, in physical pixels.
#[test]
fn a_rows_place_for_screen_readers_is_where_it_is_drawn_at_every_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut h = Harness::new(3);
        h.ctx.enable_accesskit();
        h.ctx.set_zoom_factor(scale);
        // Two frames: the scale applies from the one after it was set.
        h.frame(vec![]);
        h.frame(vec![]);
        assert_eq!(h.ctx.pixels_per_point(), scale);
        let all = nodes(&h);
        for v in h.painted.clone() {
            let row = access::row_id(Harness::id(), v.id).accesskit_id();
            let mut place = all[&row].bounds().expect("where it is");
            let mut at = Some(row);
            while let Some(id) = at {
                if let Some(t) = all[&id].transform() {
                    place = t.transform_rect_bbox(place);
                }
                at = all
                    .iter()
                    .find(|(_, n)| n.children().contains(&id))
                    .map(|(up, _)| *up);
            }
            let r = v.rect * scale;
            let drawn = [r.min.x, r.min.y, r.max.x, r.max.y].map(f64::from);
            assert_eq!(
                [place.x0, place.y0, place.x1, place.y1],
                drawn,
                "row {} at {scale}",
                v.id
            );
        }
    }
}

// ---- the selection box -------------------------------------------------------------------------

impl Harness {
    /// A drag with the left button from `from` to `to`, in `steps` moves, `modifiers` held, then
    /// let go there.
    fn drag(&mut self, from: Pos2, to: Pos2, steps: usize, modifiers: Modifiers) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.press(from, PointerButton::Primary, modifiers);
        for k in 1..=steps {
            let p = from + (to - from) * (k as f32 / steps as f32);
            // The keys still held while it moves.
            self.frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(p),
            ]);
        }
        self.release(to, PointerButton::Primary, modifiers);
    }
}

#[test]
fn a_box_dragged_from_blank_space_selects_the_rows_it_touches() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    // From below the rows up to the third row.
    h.drag(at_row(8, 0, 60.0), at_row(2, 0, 120.0), 6, Modifiers::NONE);
    assert_eq!(h.selected(), [2, 3, 4]);
    assert!(h.has_keys(), "the press gave the list the keys");
    // With Ctrl, those selected before stay.
    h.click(at_row(0, 0, 80.0));
    h.drag(at_row(7, 0, 60.0), at_row(4, 0, 60.0), 4, CTRL);
    assert_eq!(h.selected(), [0, 4]);
    // Dragged back down, the box lets go of the rows it no longer touches.
    h.frame(vec![Event::PointerMoved(at_row(8, 0, 60.0))]);
    h.press(at_row(8, 0, 60.0), PointerButton::Primary, Modifiers::NONE);
    for y in [3, 1, 3] {
        h.frame(vec![Event::PointerMoved(at_row(y, 0, 60.0))]);
    }
    assert_eq!(h.selected(), [3, 4]);
    h.release(at_row(3, 0, 60.0), PointerButton::Primary, Modifiers::NONE);
}

#[test]
fn a_box_starts_beside_a_rows_content_and_a_click_there_still_selects() {
    let mut h = Harness::new(10);
    h.ends = Some(60.0);
    h.frame(vec![]);
    // Back over the names, it selects the rows it reaches.
    h.drag(at_row(1, 0, 120.0), at_row(4, 0, 40.0), 4, Modifiers::NONE);
    assert_eq!(h.selected(), [1, 2, 3, 4]);
    h.click(at_row(6, 0, 120.0));
    assert_eq!(h.selected(), [6], "a click beside the name selects its row");
    // From the row's own content (its name), a drag selects nothing new.
    h.drag(at_row(1, 0, 30.0), at_row(4, 0, 30.0), 4, Modifiers::NONE);
    assert_eq!(h.selected(), [6]);
}

#[test]
fn a_box_in_an_empty_list_up_past_its_top_selects_nothing() {
    let mut h = Harness::new(0);
    h.frame(vec![]);
    h.drag(at_row(5, 0, 60.0), pos2(60.0, 4.0), 6, Modifiers::NONE);
    assert!(h.selected().is_empty());
    let below = pos2(60.0, TOP + 10.0 * ROW_H + 15.0);
    h.drag(at_row(5, 0, 60.0), below, 6, Modifiers::NONE);
    assert!(h.selected().is_empty());
    assert_eq!(h.st.scroll, 0);
}

/// An empty list (Registry's and Tools' lists before they are filled): every key, click, turn
/// of the wheel and look by a screen reader leaves it empty and in one piece.
#[test]
fn an_empty_list_takes_every_key_and_click_without_harm() {
    let mut h = Harness::new(0);
    h.take_keys = true;
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    h.key_with(Key::A, CTRL);
    h.click(at_row(2, 0, 60.0));
    assert!(h.has_keys(), "a press in its body gives it the keys");
    h.right_click(at_row(2, 0, 60.0));
    assert!(h.st.menu.is_none(), "no menu without a row");
    let keys = [
        Key::ArrowDown,
        Key::ArrowUp,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::PageDown,
        Key::PageUp,
        Key::Home,
        Key::End,
        Key::Space,
        Key::Enter,
        Key::Escape,
        Key::A,
        Key::C,
        Key::F10,
    ];
    for key in keys {
        for mods in [
            Modifiers::NONE,
            Modifiers::SHIFT,
            CTRL,
            CTRL | Modifiers::SHIFT,
        ] {
            h.key_with(key, mods);
        }
    }
    h.frame(vec![Event::Text("a".into())]);
    h.frame(vec![
        Event::PointerMoved(at_row(2, 0, 60.0)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, -3.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert!(h.selected().is_empty());
    assert_eq!(h.st.scroll, 0);
    let all = nodes(&h);
    let list = &all[&Harness::id().accesskit_id()];
    assert_eq!(list.size_of_set(), Some(0));
    assert_eq!(list.active_descendant(), None);
}

/// As in Explorer, the box selects the rows whose own content (box, icon, name) it reaches, not
/// those it only passes beside.
#[test]
fn a_box_selects_only_the_rows_whose_content_it_reaches() {
    let mut h = Harness::new(5);
    h.ends = Some(60.0);
    h.wide = vec![2, 4];
    h.frame(vec![]);
    // From below the rows up to the second, its left edge at 100: only the longer names.
    h.drag(at_row(8, 0, 120.0), at_row(1, 0, 100.0), 6, Modifiers::NONE);
    assert_eq!(h.selected(), [2, 4]);
    // All beside the names: none.
    h.drag(at_row(8, 0, 180.0), at_row(0, 0, 160.0), 6, Modifiers::NONE);
    assert!(h.selected().is_empty());
    // Over every name: all it spans.
    h.drag(at_row(8, 0, 120.0), at_row(1, 0, 40.0), 6, Modifiers::NONE);
    assert_eq!(h.selected(), [1, 2, 3, 4]);
}

#[test]
fn a_box_dragged_past_the_bottom_scrolls_and_keeps_selecting() {
    let mut h = Harness::new(40);
    h.ends = Some(60.0);
    h.frame(vec![]);
    let from = at_row(2, 0, 120.0);
    let below = pos2(40.0, TOP + 10.0 * ROW_H + 15.0);
    h.frame(vec![Event::PointerMoved(from)]);
    h.press(from, PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(below)]);
    // Held there half a second: 30 rows a second.
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(h.st.scroll >= 10, "scrolled: {}", h.st.scroll);
    let picked = h.selected();
    assert_eq!(picked.first(), Some(&2));
    assert!(
        *picked.last().unwrap() >= h.st.scroll + 9,
        "down to the last row in view"
    );
    // Back up past the top: it scrolls back.
    let above = pos2(40.0, TOP - 5.0);
    h.frame(vec![Event::PointerMoved(above)]);
    for _ in 0..60 {
        h.frame(vec![]);
    }
    assert_eq!(h.st.scroll, 0);
    h.release(above, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.selected(), [0, 1, 2]);
}

/// Let go past the bottom at any moment of the scroll, the box has selected no row whose content
/// it never reached: neither the one just scrolled in nor those further down.
#[test]
fn a_box_let_go_while_it_scrolls_selects_no_row_it_never_reached() {
    for held in 0..8 {
        let mut h = Harness::new(40);
        h.ends = Some(60.0);
        h.frame(vec![]);
        // Beside the names all the way down.
        let below = pos2(100.0, TOP + 10.0 * ROW_H + 40.0);
        h.press(at_row(2, 0, 120.0), PointerButton::Primary, Modifiers::NONE);
        h.frame(vec![Event::PointerMoved(below)]);
        for _ in 0..held {
            h.frame(vec![]);
        }
        h.release(below, PointerButton::Primary, Modifiers::NONE);
        assert_eq!(h.selected(), [0; 0], "let go after {held} frames");
    }
}

/// A box from the third of 100 rows, held on the sixth row in view while `jump` scrolls the list
/// to `scroll`: the rows jumped over are inside it though never drawn, and stay selected once it
/// is let go.
fn keeps_rows_jumped_over(jump: impl Fn(&mut Harness), scroll: usize) {
    let mut h = Harness::new(100);
    h.ends = Some(60.0);
    h.frame(vec![]);
    h.press(at_row(2, 0, 120.0), PointerButton::Primary, Modifiers::NONE);
    // Over the names.
    let held = at_row(5, 0, 40.0);
    h.frame(vec![Event::PointerMoved(held)]);
    jump(&mut h);
    h.frame(vec![]);
    assert_eq!(h.st.scroll, scroll);
    let inside: Vec<usize> = (2..=scroll + 5).collect();
    assert_eq!(h.selected(), inside, "held");
    h.release(held, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.selected(), inside, "let go");
}

#[test]
fn a_box_let_go_keeps_the_rows_end_jumped_over() {
    keeps_rows_jumped_over(
        |h| {
            h.key(Key::End);
        },
        90,
    );
}

#[test]
fn a_box_let_go_keeps_the_rows_a_long_wheel_turn_jumped_over() {
    let turn = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Page,
        delta: vec2(0.0, -3.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    };
    keeps_rows_jumped_over(
        |h| {
            h.frame(vec![turn.clone()]);
        },
        30,
    );
}

/// The rows can go while a box is dragged (Analyze started again): nothing is left to select.
#[test]
fn a_list_emptied_under_a_box_takes_the_drag_without_harm() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    let from = at_row(8, 0, 60.0);
    h.press(from, PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(at_row(3, 0, 60.0))]);
    assert_eq!(h.selected(), [3, 4]);
    h.rows.clear();
    // Up past the top, from below: the box spans every row there was.
    let above = pos2(60.0, 4.0);
    h.frame(vec![Event::PointerMoved(above)]);
    h.release(above, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(h.st.scroll, 0);
}

// ---- tips and Ctrl+A ---------------------------------------------------------------------------

#[test]
fn the_pointer_resting_on_a_row_asks_for_its_tip() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    let out = h.frame(vec![Event::PointerMoved(at_row(1, 0, 80.0))]);
    assert_eq!(out.tip, None, "not at once");
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(1));
    // Another row: its own wait.
    let out = h.frame(vec![Event::PointerMoved(at_row(3, 0, 80.0))]);
    assert_eq!(out.tip, None);
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(3));
    // A press hides it; off the rows, none.
    let out = h.press(at_row(3, 0, 80.0), PointerButton::Primary, Modifiers::NONE);
    assert_eq!(out.tip, None);
    h.release(at_row(3, 0, 80.0), PointerButton::Primary, Modifiers::NONE);
    h.frame(vec![Event::PointerMoved(at_row(8, 0, 80.0))]);
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, None);
}

/// Whoever uses the keys gets the same tip: the focused row's, until the pointer moves again.
#[test]
fn the_keys_ask_for_the_focused_rows_tip() {
    let mut h = Harness::new(5);
    h.frame(vec![]);
    // The pointer stays over row 1, where it clicked.
    h.click(at_row(1, 0, 80.0));
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(1));
    assert_eq!(h.key(Key::ArrowDown).tip, None, "not at once");
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(2));
    // The next row: its own wait.
    assert_eq!(h.key(Key::ArrowDown).tip, None);
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(3));
    // The pointer again.
    h.frame(vec![Event::PointerMoved(at_row(0, 0, 80.0))]);
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, Some(0));
    // The keys in another control: no row of this list.
    h.key(Key::ArrowDown);
    h.key(Key::Tab);
    h.frame(vec![Event::PointerMoved(at_row(8, 0, 80.0))]);
    assert_eq!(h.frame_after(TIP_DELAY, vec![]).tip, None);
}

fn ctrl_a() -> Vec<Event> {
    vec![Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: CTRL,
    }]
}

#[test]
fn ctrl_a_on_the_page_selects_all_in_its_main_list() {
    let mut h = Harness::new(4);
    h.take_keys = true;
    h.text = Some(Id::unique("a text field"));
    h.second = Some(ListState::default());
    h.frame(vec![]);
    // Another control has the keys (the list wasn't clicked): Ctrl+A still selects all in the
    // page's main list, which takes the keys.
    h.ctx.memory_mut(|m| m.request_focus(h.other));
    h.frame(vec![]);
    h.frame(ctrl_a());
    assert_eq!(h.selected(), [0, 1, 2, 3]);
    assert!(h.has_keys());
    // A text field has the keys: Ctrl+A is its own.
    h.click(at_row(0, 0, 80.0));
    h.ctx
        .memory_mut(|m| m.request_focus(Id::unique("a text field")));
    h.frame(vec![]);
    h.frame(ctrl_a());
    assert_eq!(h.selected(), [0]);
    // Another list has the keys: Ctrl+A selects all in that one.
    h.click(pos2(250.0, 9.0));
    h.frame(ctrl_a());
    assert_eq!(h.selected(), [0]);
    let rows2 = [0, 1, 2];
    assert_eq!(h.second.as_ref().unwrap().sel.ids_in(&rows2), rows2);
}

/// A header of three 60 px columns at y 0 to 20, the last one not sortable, run frame by frame
/// (#111).
struct Head {
    ctx: Context,
    st: ListState,
    time: f64,
    cells: Vec<super::header::Cell>,
    update: Option<egui::accesskit::TreeUpdate>,
}

impl Head {
    fn new() -> Head {
        Head {
            ctx: Context::default(),
            st: ListState::default(),
            time: 0.0,
            cells: Vec::new(),
            update: None,
        }
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        events.insert(0, Event::ModifiersChanged(held(&events)));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let st = &mut self.st;
        let mut cells = Vec::new();
        let mut out = self.ctx.run_ui(input, |ui| {
            let cols: Vec<Column> = (0..3)
                .map(|i| Column {
                    title: ["Name", "Size", "Box"][i],
                    rect: Rect::from_min_size(pos2(60.0 * i as f32, 0.0), vec2(59.0, 20.0)),
                    sortable: i < 2,
                })
                .collect();
            cells = header(ui, Id::unique("test header"), &cols, st);
        });
        out.textures_delta.clear();
        self.cells = cells;
        self.update = out.platform_output.accesskit_update.take();
    }

    fn button(&mut self, p: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(p),
            Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, p: Pos2) {
        self.button(p, true);
        self.button(p, false);
    }
}

#[test]
fn a_header_click_sorts_then_the_other_way_then_unsorts() {
    let mut h = Head::new();
    h.frame(vec![]);
    h.click(pos2(30.0, 10.0));
    assert_eq!(h.st.sort, Some((0, true)));
    h.click(pos2(30.0, 10.0));
    assert_eq!(h.st.sort, Some((0, false)));
    h.click(pos2(30.0, 10.0));
    assert_eq!(h.st.sort, None);
    // Another column starts at ascending, and the sort moves to it.
    h.click(pos2(30.0, 10.0));
    h.click(pos2(90.0, 10.0));
    assert_eq!(h.st.sort, Some((1, true)));
    // A column that doesn't sort ignores clicks.
    h.click(pos2(150.0, 10.0));
    assert_eq!(h.st.sort, Some((1, true)));
}

#[test]
fn the_sorted_header_is_highlighted_and_says_its_direction() {
    let t = crate::theme::get();
    let mut h = Head::new();
    h.frame(vec![]);
    assert!(h.cells.iter().all(|c| c.sorted.is_none()));
    assert_eq!(h.cells[0].bg(t.content_bg), t.content_bg, "at rest");
    h.click(pos2(30.0, 10.0));
    // The pointer leaves: only the sort shows.
    h.frame(vec![Event::PointerMoved(pos2(300.0, 200.0))]);
    assert_eq!(h.cells[0].sorted, Some(true));
    assert_eq!(h.cells[0].bg(t.content_bg), t.header_sorted);
    assert_eq!(h.cells[1].sorted, None);
    h.click(pos2(30.0, 10.0));
    h.frame(vec![Event::PointerMoved(pos2(300.0, 200.0))]);
    assert_eq!(h.cells[0].sorted, Some(false));
}

#[test]
fn a_header_is_lit_under_the_pointer_and_darker_while_held() {
    let t = crate::theme::get();
    let mut h = Head::new();
    h.frame(vec![]);
    h.frame(vec![Event::PointerMoved(pos2(90.0, 10.0))]);
    assert_eq!(h.cells[1].look, Look::Hot);
    assert_eq!(h.cells[0].look, Look::Rest);
    assert_eq!(h.cells[1].bg(t.content_bg), t.header_hot);
    h.button(pos2(90.0, 10.0), true);
    h.frame(vec![]);
    assert_eq!(h.cells[1].look, Look::Pressed);
    assert_eq!(h.cells[1].bg(t.content_bg), t.header_press);
    h.button(pos2(90.0, 10.0), false);
    assert_eq!(h.cells[1].look, Look::Hot);
    // A column that doesn't sort doesn't light.
    h.frame(vec![Event::PointerMoved(pos2(150.0, 10.0))]);
    assert_eq!(h.cells[2].look, Look::Rest);
}

/// A screen reader finds each header that sorts by its title, with its sort; it is no keyboard
/// stop, and the reader's click sorts by it.
#[test]
fn screen_readers_get_each_headers_title_and_sort() {
    use egui::accesskit::{Action, Role, SortDirection};
    let mut h = Head::new();
    h.ctx.enable_accesskit();
    h.frame(vec![]);
    let id = |i| super::header::header_id(Id::unique("test header"), i);
    let node = |h: &Head, i: usize| {
        let u = h.update.as_ref().expect("AccessKit is on");
        let at = id(i).accesskit_id();
        u.nodes
            .iter()
            .find(|(n, _)| *n == at)
            .map(|(_, n)| n.clone())
    };
    let size = node(&h, 1).expect("the header's node");
    assert_eq!(size.role(), Role::ColumnHeader);
    assert_eq!(size.label(), Some("Size"));
    assert_eq!((size.sort_direction(), size.description()), (None, None));
    assert!(size.supports_action(Action::Click) && !size.supports_action(Action::Focus));
    assert!(node(&h, 2).is_none(), "a column that doesn't sort");
    for (dir, words) in [
        (SortDirection::Ascending, "sorted ascending"),
        (SortDirection::Descending, "sorted descending"),
    ] {
        h.frame(vec![ask(id(1), Action::Click)]);
        let size = node(&h, 1).unwrap();
        assert_eq!(size.sort_direction(), Some(dir));
        assert_eq!(size.description(), Some(words));
        assert_eq!(node(&h, 0).unwrap().sort_direction(), None);
    }
    h.frame(vec![ask(id(1), Action::Click)]);
    assert_eq!(node(&h, 1).unwrap().sort_direction(), None);
}

/// New values under the same rows: the sort stays, worked out again from them.
#[test]
fn new_values_are_sorted_again_when_told() {
    let mut st = ListState {
        sort: Some((0, true)),
        ..ListState::default()
    };
    assert_eq!(st.sorted(&[0, 1], |id, _| SortKey::Num(id as f64)), [0, 1]);
    let turned = |id: usize, _| SortKey::Num(-(id as f64));
    st.values_changed();
    assert_eq!(st.sorted(&[0, 1], turned), [1, 0]);
    assert_eq!(st.sort, Some((0, true)));
}

#[test]
fn the_rows_follow_the_sort_and_each_key_is_worked_out_once_per_sort() {
    let calls = std::cell::Cell::new(0);
    let sizes = [30.0, 10.0, 20.0];
    let key = |id: usize, _| {
        calls.set(calls.get() + 1);
        SortKey::Num(sizes[id])
    };
    let mut st = ListState::default();
    assert_eq!(st.sorted(&[0, 1, 2], key), [0, 1, 2]);
    assert_eq!(calls.get(), 0, "unsorted: no keys");
    st.sort = Some((0, true));
    for _ in 0..5 {
        // Frame after frame, the same sort of the same rows.
        assert_eq!(st.sorted(&[0, 1, 2], key), [1, 2, 0]);
    }
    assert_eq!(calls.get(), 3, "once per row, not per frame or comparison");
    st.sort = Some((0, false));
    assert_eq!(st.sorted(&[0, 1, 2], key), [0, 2, 1]);
    assert_eq!(calls.get(), 6);
    // New rows: worked out again.
    assert_eq!(st.sorted(&[0, 1], key), [0, 1]);
    assert_eq!(calls.get(), 8);
}

#[test]
fn copy_and_the_selection_follow_the_sorted_order() {
    let sizes = [30.0, 10.0, 20.0, 40.0, 0.0];
    let mut h = Harness::new(5);
    h.frame(vec![]);
    // Rows 0 and 2 selected (ids 0 and 2, in the list's own order).
    h.click(at_row(0, 0, 80.0));
    h.click_with(at_row(2, 0, 80.0), CTRL);
    // Sorted by size: ids 4, 1, 2, 0, 3.
    h.st.sort = Some((0, true));
    h.rows =
        h.st.sorted(&[0, 1, 2, 3, 4], |id, _| SortKey::Num(sizes[id]));
    assert_eq!(h.rows, [4, 1, 2, 0, 3]);
    h.frame(vec![]);
    assert_eq!(h.selected(), [2, 0], "the same rows, in the order shown");
    assert_eq!(h.frame(vec![Event::Copy]).copy, Some(vec![2, 0]));
}

#[test]
fn a_new_sort_keeps_the_focused_row_in_view() {
    let all: Vec<usize> = (0..40).collect();
    let key = |id: usize, _| SortKey::Num(id as f64);
    let mut h = Harness::new(40);
    h.rows = h.st.sorted(&all, key);
    h.frame(vec![]);
    h.click(at_row(3, 0, 80.0));
    assert_eq!(h.st.scroll, 0);
    // Sorted the other way: the focused row (id 3) goes to the 37th place, out of view; the
    // list scrolls to it.
    h.st.sort = Some((0, false));
    h.rows = h.st.sorted(&all, key);
    h.frame(vec![]);
    let place = h.rows.iter().position(|r| *r == 3).unwrap();
    assert_eq!(place, 36);
    assert!(
        h.st.scroll <= place && place < h.st.scroll + 10,
        "row in view: scroll {}",
        h.st.scroll
    );
    assert_eq!(h.selected(), [3], "the selection stays on its row");
    // The same sort frame after frame: the list may be scrolled away from it again.
    h.st.scroll = 0;
    h.rows = h.st.sorted(&all, key);
    h.frame(vec![]);
    assert_eq!(h.st.scroll, 0);
}
