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
        let mut out = self.ctx.run_ui(input, |ui| {
            if hidden {
                return;
            }
            let list = List {
                id: Harness::id(),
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
                name: &|id| ["apple", "banana", "cherry", "apricot"][id % 4].to_string(),
                menu: &menu,
                take_keys,
            };
            result = show(ui, st, &list, |_, v| painted.push(*v));
            // Another control below the list, for the keyboard's Tab.
            ui.interact(
                Rect::from_min_size(pos2(0.0, 250.0), vec2(80.0, 20.0)),
                other,
                Sense::click(),
            );
        });
        out.textures_delta.clear();
        self.painted = painted;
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
}

/// A header of three 60 px columns at y 0 to 20, the last one not sortable, run frame by frame
/// (#111).
struct Head {
    ctx: Context,
    st: ListState,
    time: f64,
    cells: Vec<super::header::Cell>,
}

impl Head {
    fn new() -> Head {
        Head {
            ctx: Context::default(),
            st: ListState::default(),
            time: 0.0,
            cells: Vec::new(),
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
                    rect: Rect::from_min_size(pos2(60.0 * i as f32, 0.0), vec2(59.0, 20.0)),
                    sortable: i < 2,
                })
                .collect();
            cells = header(ui, Id::unique("test header"), &cols, st);
        });
        out.textures_delta.clear();
        self.cells = cells;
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
