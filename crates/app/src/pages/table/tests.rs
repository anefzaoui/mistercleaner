//! The shared table run headless: its columns, order, sideways scrolling, tips and copy.

use super::*;
use egui::{Context, Modifiers, MouseWheelUnit, PointerButton, RawInput};

const AREA: Rect = Rect::from_min_max(pos2(10.0, 10.0), pos2(410.0, 190.0));

/// Rows of text cells by id; ids are the places in `cells`.
#[derive(Default)]
struct Made {
    cells: Vec<Vec<String>>,
    dim: Vec<usize>,
    notes: Vec<usize>,
    /// How many cells were asked for.
    asked: std::cell::Cell<usize>,
}

impl Rows for Made {
    fn cell(&self, id: usize, col: usize) -> String {
        self.asked.set(self.asked.get() + 1);
        self.cells[id].get(col).cloned().unwrap_or_default()
    }
    fn key(&self, id: usize, col: usize) -> SortKey {
        match self.cell(id, col).parse::<f64>() {
            _ if self.cell(id, col).is_empty() => SortKey::Missing,
            Ok(n) => SortKey::Num(n),
            Err(_) => SortKey::text(&self.cell(id, col)),
        }
    }
    fn name(&self, id: usize) -> String {
        self.cell(id, 0)
    }
    fn dim(&self, id: usize) -> bool {
        self.dim.contains(&id)
    }
    fn note(&self, id: usize) -> Option<String> {
        self.notes.contains(&id).then(|| format!("note {id}"))
    }
}

struct Harness {
    ctx: Context,
    st: State,
    rows: Made,
    cols: Vec<Col>,
    levels: Vec<u8>,
    message: Option<&'static str>,
    time: f64,
}

impl Harness {
    fn new(cols: &[Col], rows: &[&[&str]]) -> Harness {
        Harness {
            ctx: Context::default(),
            st: State::default(),
            rows: Made {
                cells: rows
                    .iter()
                    .map(|r| r.iter().map(|c| c.to_string()).collect())
                    .collect(),
                ..Made::default()
            },
            cols: cols.to_vec(),
            levels: Vec::new(),
            message: None,
            time: 0.0,
        }
    }

    /// One frame with `events`; the texts drawn, and what was copied.
    fn frame(&mut self, dt: f64, mut events: Vec<Event>) -> (Vec<text::Seen>, Vec<String>) {
        self.time += dt;
        let held = events
            .iter()
            .find_map(|e| match e {
                Event::Key { modifiers, .. } | Event::MouseWheel { modifiers, .. } => {
                    Some(*modifiers)
                }
                _ => None,
            })
            .unwrap_or_default();
        events.insert(0, Event::ModifiersChanged(held));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let ids: Vec<usize> = (0..self.rows.cells.len()).collect();
        let mut out = self.ctx.run_ui(input, |ui| {
            let t = Table {
                id: id(),
                label: "Made up",
                area: AREA,
                head_h: 34.0,
                row_h: 20.0,
                cols: &self.cols,
                ids: &ids,
                levels: &self.levels,
                message: self.message,
                menu: &[Command::Copy],
                take_keys: false,
                dev: "test",
            };
            show(ui, &t, &self.rows, &mut self.st);
        });
        out.textures_delta.clear();
        let copied = out
            .platform_output
            .commands
            .into_iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t),
                _ => None,
            })
            .collect();
        (text::take_drawn(), copied)
    }

    fn drawn(&mut self, events: Vec<Event>) -> Vec<String> {
        self.frame(0.1, events)
            .0
            .into_iter()
            .map(|s| s.text)
            .collect()
    }

    fn click(&mut self, p: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        };
        self.frame(0.1, vec![Event::PointerMoved(p), button(true)]);
        self.frame(0.1, vec![button(false)]);
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::default());
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        let press = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(0.1, vec![press(true)]);
        self.frame(0.1, vec![press(false)]);
    }
}

fn id() -> Id {
    Id::unique("test table")
}

/// The middle of row `i`, at `x`.
fn row(i: usize, x: f32) -> Pos2 {
    pos2(x, AREA.top() + 34.0 + i as f32 * 20.0 + 10.0)
}

fn title(x: f32) -> Pos2 {
    pos2(x, AREA.top() + 15.0)
}

const A: Col = Col::new("Name", 200.0);
const N: Col = Col {
    right: true,
    ..Col::new("Size", 200.0)
};

#[test]
fn a_text_is_measured_as_it_is_drawn_and_cut_where_it_ends() {
    let mut h = Harness::new(&[A], &[]);
    h.frame(0.1, vec![]);
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        for s in [
            "Example Chat",
            "C:\\Program Files\\AV To.exe",
            "WAVE éß 123",
        ] {
            assert_eq!(measure(ui, s), text::width(ui, s, UI), "{s}");
            assert_eq!(fit(ui, s, measure(ui, s)), (s.to_string(), false));
            let (cut, short) = fit(ui, s, measure(ui, s) - 1.0);
            assert!(short && cut.ends_with('…') && measure(ui, &cut) < measure(ui, s));
        }
        assert_eq!(fit(ui, "abc", 0.0), ("…".to_string(), true));
        assert_eq!(fit(ui, "", 0.0), (String::new(), false));
        let lines = wrap(ui, "one two three four five", measure(ui, "three four"));
        assert_eq!(lines, ["one two", "three four", "five"]);
    });
    out.textures_delta.clear();
}

/// Headings stay where they are, a sort orders each group's rows, and a missing value is last.
#[test]
fn a_sort_works_inside_each_group() {
    let mut h = Harness::new(
        &[A, N],
        &[
            &["First"],
            &["b", "2"],
            &["a", "10"],
            &["Second"],
            &["d", ""],
            &["c", "1"],
        ],
    );
    h.levels = vec![0, 1, 1, 0, 1, 1];
    let names = |d: Vec<String>| -> Vec<String> {
        d.into_iter()
            .filter(|s| ["First", "Second", "a", "b", "c", "d"].contains(&s.as_str()))
            .collect()
    };
    assert_eq!(
        names(h.drawn(vec![])),
        ["First", "b", "a", "Second", "d", "c"]
    );
    h.click(title(30.0));
    assert_eq!(
        names(h.drawn(vec![])),
        ["First", "a", "b", "Second", "c", "d"]
    );
    // By number, not by text: 2 before 10; nothing known comes last.
    let x = h.st.widths.as_ref().unwrap().1[0] + AREA.left() + 10.0;
    h.click(title(x));
    assert_eq!(
        names(h.drawn(vec![])),
        ["First", "b", "a", "Second", "c", "d"]
    );
}

#[test]
fn a_heading_spans_the_row_and_copies_alone() {
    let long = "A heading much longer than the names of the rows under it";
    let mut h = Harness::new(&[A, N], &[&[long], &["b", "2"]]);
    h.levels = vec![0, 1];
    assert!(h.drawn(vec![]).contains(&long.to_string()));
    assert!(h.st.widths.as_ref().unwrap().1[0] < 100.0);
    h.click(row(0, 30.0));
    assert_eq!(h.frame(0.1, vec![Event::Copy]).1, [long]);
    h.click(row(1, 30.0));
    assert_eq!(h.frame(0.1, vec![Event::Copy]).1, ["b\t2"]);
}

#[test]
fn numbers_end_at_their_columns_right_edge() {
    let mut h = Harness::new(&[A, N], &[&["a", "1"], &["b", "1000"]]);
    let (drawn, _) = h.frame(0.1, vec![]);
    let at = |s: &str| drawn.iter().find(|d| d.text == s).unwrap().pos.x;
    let (one, thousand) = (at("1"), at("1000"));
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        assert_eq!(one + measure(ui, "1"), thousand + measure(ui, "1000"));
    });
    out.textures_delta.clear();
}

/// Values that come late, under the same ids: the columns grow, the selection stays.
#[test]
fn late_values_widen_a_column_and_keep_the_selection() {
    let mut h = Harness::new(
        &[A, Col::new("Publisher", 200.0)],
        &[&["a", ""], &["b", ""]],
    );
    h.frame(0.1, vec![]);
    h.click(row(1, 30.0));
    let before = h.st.widths.clone().unwrap().1;
    h.rows.cells[0][1] = "A publisher with a long name".into();
    h.st.changed();
    h.frame(0.1, vec![]);
    let after = h.st.widths.clone().unwrap().1;
    assert_eq!(before[0], after[0]);
    assert!(after[1] > before[1]);
    assert!(h.st.list.sel.contains(1) && !h.st.list.sel.contains(0));
}

/// Columns wider than the table: the keys, the wheel and the bar's arrow move them, never past
/// their ends; narrower ones don't move.
#[test]
fn wide_columns_scroll_sideways() {
    let wide = "a long text that takes all of its column's room and is cut there at last";
    let col = |t| Col::new(t, 300.0);
    let mut h = Harness::new(&[col("One"), col("Two")], &[&[wide, wide], &["b", "c"]]);
    h.frame(0.1, vec![]);
    let most = h.st.widths.as_ref().unwrap().1.iter().sum::<f32>() - AREA.width();
    assert!(most > 100.0);
    h.key(Key::ArrowRight);
    assert_eq!(h.st.x, 0.0, "the table doesn't have the keys yet");
    h.click(row(1, 30.0));
    h.key(Key::ArrowRight);
    h.key(Key::ArrowRight);
    assert_eq!(h.st.x, 2.0 * STEP);
    h.key(Key::ArrowLeft);
    assert_eq!(h.st.x, STEP);
    let wheel = |delta, modifiers| Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers,
    };
    h.frame(0.1, vec![wheel(vec2(0.0, -1.0), Modifiers::SHIFT)]);
    assert_eq!(h.st.x, 4.0 * STEP);
    h.frame(0.1, vec![wheel(vec2(0.0, -1.0), Modifiers::NONE)]);
    assert_eq!(h.st.x, 4.0 * STEP, "without Shift the wheel moves the rows");
    h.frame(0.1, vec![wheel(vec2(-90.0, 0.0), Modifiers::NONE)]);
    assert_eq!(h.st.x, most.round());
    // The bar's left arrow: one step, and the list has the keys.
    h.click(pos2(AREA.left() + 5.0, AREA.bottom() - 8.0));
    assert_eq!(h.st.x, most.round() - STEP);

    let mut h = Harness::new(&[A], &[&["a"]]);
    h.click(row(0, 30.0));
    h.key(Key::ArrowRight);
    assert_eq!(h.st.x, 0.0);
}

/// Where the rows stand under headings, Left and Right go between them; with Ctrl they move the
/// columns, so the right side is reached without a mouse. The same with Ctrl without headings.
#[test]
fn ctrl_and_the_side_keys_move_the_columns_of_a_table_with_headings() {
    let wide = "a long text that takes all of its column's room and is cut there at last";
    let col = |t| Col::new(t, 300.0);
    let mut h = Harness::new(&[col("One"), col("Two")], &[&["Group"], &[wide, wide]]);
    h.levels = vec![0, 1];
    h.frame(0.1, vec![]);
    h.click(row(1, 30.0));
    h.key_with(Key::ArrowRight, Modifiers::COMMAND);
    h.key_with(Key::ArrowRight, Modifiers::COMMAND);
    assert_eq!(h.st.x, 2.0 * STEP);
    h.key_with(Key::ArrowLeft, Modifiers::COMMAND);
    assert_eq!(h.st.x, STEP);
    assert!(h.st.list.sel.contains(1), "the selection stays");
    h.key(Key::ArrowLeft);
    assert_eq!(h.st.x, STEP, "alone it goes to the heading");
    assert!(h.st.list.sel.contains(0));
    h.levels.clear();
    h.key_with(Key::ArrowLeft, Modifiers::COMMAND);
    assert_eq!(h.st.x, 0.0);
}

/// A drag from a row's blank part selects the rows whose names it reaches, as in the app's other
/// lists and in Explorer.
#[test]
fn a_drag_from_a_rows_blank_part_selects_what_it_passes() {
    let mut h = Harness::new(
        &[A, N],
        &[&["a", "1"], &["b", "2"], &["c", "3"], &["d", "4"]],
    );
    h.frame(0.1, vec![]);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::default(),
    };
    let selected =
        |h: &Harness| -> Vec<usize> { (0..4).filter(|i| h.st.list.sel.contains(*i)).collect() };
    let (from, to) = (row(0, 380.0), row(2, 24.0));
    h.frame(0.1, vec![Event::PointerMoved(from)]);
    h.frame(0.1, vec![button(from, true)]);
    h.frame(0.1, vec![Event::PointerMoved(row(1, 360.0))]);
    assert_eq!(selected(&h), [0; 0], "beside the names");
    h.frame(0.1, vec![Event::PointerMoved(to)]);
    h.frame(0.1, vec![button(to, false)]);
    assert_eq!(selected(&h), [0, 1, 2]);
}

/// Thousands of rows: a frame asks only for the cells in view; new values are read once each,
/// however many came with the frame.
#[test]
fn thousands_of_rows_ask_for_no_more_cells_than_needed() {
    const N_ROWS: usize = 5000;
    let mut h = Harness::new(&[A, N], &[]);
    h.rows.cells = (0..N_ROWS)
        .map(|i| vec![format!("Program {i}"), i.to_string()])
        .collect();
    let asked = |h: &mut Harness| {
        h.rows.asked.set(0);
        h.frame(0.1, vec![]);
        h.rows.asked.get()
    };
    // Eight rows in view, two cells each, their names for screen readers, some slack.
    const VIEW: usize = 60;
    let first = asked(&mut h);
    assert!(first <= 2 * N_ROWS + VIEW, "{first}");
    let quiet = asked(&mut h);
    assert!(quiet <= VIEW, "{quiet}");
    for _ in 0..500 {
        h.st.changed();
    }
    let changed = asked(&mut h);
    assert!(changed <= 2 * N_ROWS + VIEW, "{changed}");
}

/// The two bars take room from each other: rows that just fit don't once the lower bar is there.
#[test]
fn each_bar_leaves_room_for_the_other() {
    let cols = [Col::new("One", 300.0), Col::new("Two", 300.0)];
    let table = |cols: &'static [Col]| Table {
        id: id(),
        label: "",
        area: AREA,
        head_h: 34.0,
        row_h: 20.0,
        cols,
        ids: &[],
        levels: &[],
        message: None,
        menu: &[],
        take_keys: false,
        dev: "",
    };
    let t = table(Box::leak(Box::new(cols)));
    // 146 px of rows: seven whole ones.
    assert!(!bars(&t, &[100.0, 100.0], 7).0);
    assert!(bars(&t, &[100.0, 100.0], 8).0);
    let (down, across, _) = bars(&t, &[250.0, 250.0], 7);
    assert!(down && across, "the lower bar hides the seventh row");
    let (down, across, _) = bars(&t, &[200.0, 190.0], 8);
    assert!(down && across, "the side bar takes the last 17 px");
    // A column that fills gives way first, down to its least width.
    let fill = [
        Col::new("One", 300.0),
        Col {
            fill: true,
            ..Col::new("Two", 0.0)
        },
    ];
    let t = table(Box::leak(Box::new(fill)));
    assert_eq!(
        bars(&t, &[100.0, 160.0], 1),
        (false, false, vec![100.0, 300.0])
    );
    assert_eq!(
        bars(&t, &[100.0, 160.0], 8),
        (true, false, vec![100.0, 283.0])
    );
    assert_eq!(
        bars(&t, &[300.0, 160.0], 1),
        (false, true, vec![300.0, 160.0])
    );
}

/// A cut cell shows whole under the pointer; a whole one adds nothing; the row's note shows.
#[test]
fn a_cut_cell_and_a_note_show_in_tips() {
    let long = "a long text that is cut in its narrow column";
    let narrow = Col::new("Name", 60.0);
    let mut h = Harness::new(&[narrow, N], &[&[long, "1"], &["b", "2"]]);
    h.rows.notes = vec![1];
    let rest = |h: &mut Harness, p: Pos2| {
        h.frame(0.1, vec![Event::PointerMoved(p)]);
        h.frame(1.0, vec![]);
        h.drawn(vec![])
    };
    assert!(!h.drawn(vec![]).contains(&long.to_string()));
    assert!(rest(&mut h, row(0, 30.0)).contains(&long.to_string()));
    let size = h.st.widths.as_ref().unwrap().1[0] + AREA.left() + 10.0;
    assert!(!rest(&mut h, row(0, size)).contains(&long.to_string()));
    assert!(rest(&mut h, row(1, 30.0)).contains(&"note 1".to_string()));
}

#[test]
fn an_empty_table_says_why() {
    let mut h = Harness::new(&[A], &[]);
    h.message = Some("Nothing starts with Windows.");
    assert!(
        h.drawn(vec![])
            .contains(&"Nothing starts with Windows.".to_string())
    );
}

/// A cell's bar takes room of its own: the column is that much wider and the text starts after it;
/// an empty one, a full one and one out of range stay inside their place.
#[test]
fn a_bar_stands_before_its_text() {
    struct Barred(Made, Option<f32>);
    impl Rows for Barred {
        fn cell(&self, id: usize, col: usize) -> String {
            self.0.cell(id, col)
        }
        fn key(&self, id: usize, col: usize) -> SortKey {
            self.0.key(id, col)
        }
        fn name(&self, id: usize) -> String {
            self.0.name(id)
        }
        fn bar(&self, _: usize, col: usize) -> Option<(f32, Color32)> {
            self.1.filter(|_| col == 1).map(|full| (full, Color32::RED))
        }
    }
    let run = |full: Option<f32>| {
        let made = Made {
            cells: vec![vec!["a".into(), "a longer text here".into()]],
            ..Made::default()
        };
        let rows = Barred(made, full);
        let (ctx, mut st) = (Context::default(), State::default());
        text::take_drawn();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let t = Table {
                id: id(),
                label: "Made up",
                area: AREA,
                head_h: 34.0,
                row_h: 20.0,
                cols: &[Col::new("A", 60.0), Col::new("B", 120.0)],
                ids: &[0],
                levels: &[],
                message: None,
                menu: &[],
                take_keys: false,
                dev: "test",
            };
            show(ui, &t, &rows, &mut st);
        });
        out.textures_delta.clear();
        let red: f32 = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == Color32::RED) => {
                    Some(m.calc_bounds().width())
                }
                _ => None,
            })
            .sum();
        let drawn = text::take_drawn();
        let x = drawn
            .iter()
            .find(|s| s.text == "a longer text here")
            .unwrap()
            .pos
            .x;
        (x, st.widths.unwrap().1[1], red)
    };
    let (x, width, red) = run(None);
    assert_eq!(red, 0.0);
    for (full, long) in [
        (0.0, 0.0),
        (0.001, 1.0),
        (0.5, 28.0),
        (1.0, 56.0),
        (7.0, 56.0),
    ] {
        assert_eq!(
            run(Some(full)),
            (x + SHARE_ROOM, width + SHARE_ROOM, long),
            "{full}"
        );
    }
}
