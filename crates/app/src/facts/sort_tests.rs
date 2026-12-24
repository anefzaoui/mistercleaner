//! System Info's tables sort by their headers (#111, #77), checked from the outside: the view is
//! run frame by frame without a window, clicked where its headers and rows are (as a screen
//! reader is told), and read back through what it copies.

use std::collections::HashMap;

use egui::accesskit::{self, Action, Node, NodeId, Role, SortDirection};
use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use mcl_sysinfo::{Column, Page, Section, Table};

use super::{View, show};

/// The view on a page, run frame by frame.
pub(super) struct Harness {
    pub ctx: Context,
    pub view: View,
    pub page: Page,
    time: f64,
    pub nodes: Vec<(NodeId, Node)>,
    /// The node a screen reader is told has the focus.
    pub focus: Option<NodeId>,
    pub copied: Option<String>,
    /// Where the last frame painted selected text.
    painted: Vec<Rect>,
    /// The texts the last frame drew, and where (in points).
    pub texts: Vec<(Rect, String)>,
    /// The category the last frame asked for.
    pub opened: Option<String>,
}

impl Harness {
    pub fn new(page: Page) -> Harness {
        Harness::with(page, true)
    }

    /// The view with a screen reader listening, or without one.
    pub fn with(page: Page, reader: bool) -> Harness {
        let ctx = Context::default();
        if reader {
            ctx.enable_accesskit();
        }
        let mut h = Harness {
            ctx,
            view: View::default(),
            page,
            time: 0.0,
            nodes: Vec::new(),
            focus: None,
            copied: None,
            painted: Vec::new(),
            texts: Vec::new(),
            opened: None,
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    pub fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                Event::Key { modifiers, .. } | Event::PointerButton { modifiers, .. } => {
                    Some(*modifiers)
                }
                _ => None,
            })
            .unwrap_or_default();
        events.insert(0, Event::ModifiersChanged(modifiers));
        let area = Rect::from_min_size(Pos2::ZERO, vec2(760.0, 600.0));
        let input = RawInput {
            screen_rect: Some(area),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (view, page) = (&mut self.view, &self.page);
        let mut asked = None;
        let mut out = self.ctx.run_ui(input, |ui| {
            asked = show(ui, area, page, view, &|_| None, &|_| None);
        });
        self.opened = asked.map(|super::Asked::Open(id)| id);
        self.texts = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => {
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    Some((r, t.galley.text().to_string()))
                }
                _ => None,
            })
            .collect();
        out.textures_delta.clear();
        let selected = crate::theme::get().text_select;
        self.painted = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == selected => Some(r.rect),
                _ => None,
            })
            .collect();
        for c in out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t);
            }
        }
        if let Some(u) = out.platform_output.accesskit_update {
            self.focus = Some(u.focus);
            self.nodes = u.nodes;
        }
    }

    fn button(&mut self, p: Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(p),
            Event::PointerButton {
                pos: p,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    /// A click, long enough after the last one not to be the second half of a double click.
    pub fn click(&mut self, p: Pos2) {
        self.time += 2.0;
        self.button(p, PointerButton::Primary, true);
        self.button(p, PointerButton::Primary, false);
        self.frame(vec![]);
    }

    fn double_click(&mut self, p: Pos2) {
        self.time += 2.0;
        for pressed in [true, false, true, false] {
            self.button(p, PointerButton::Primary, pressed);
        }
        self.frame(vec![]);
    }

    pub fn right_click(&mut self, p: Pos2) {
        self.time += 2.0;
        self.button(p, PointerButton::Secondary, true);
        self.button(p, PointerButton::Secondary, false);
        self.frame(vec![]);
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.time += 2.0;
        self.button(from, PointerButton::Primary, true);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.button(to, PointerButton::Primary, false);
        self.frame(vec![]);
    }

    pub fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    /// The selection as Ctrl+C copies it.
    pub fn copy(&mut self) -> String {
        self.copied = None;
        self.frame(vec![Event::Copy]);
        self.copied.take().unwrap_or_default()
    }

    /// The nodes with role `role`, in the tree's order.
    pub fn role(&self, role: Role) -> Vec<(NodeId, Node)> {
        let by_id: HashMap<NodeId, &Node> = self.nodes.iter().map(|(i, n)| (*i, n)).collect();
        let children: std::collections::HashSet<NodeId> = self
            .nodes
            .iter()
            .flat_map(|(_, n)| n.children().iter().copied())
            .collect();
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self
            .nodes
            .iter()
            .map(|(i, _)| *i)
            .filter(|i| !children.contains(i))
            .collect();
        while let Some(id) = stack.pop() {
            let Some(n) = by_id.get(&id) else { continue };
            if n.role() == role {
                out.push((id, (*n).clone()));
            }
            stack.extend(n.children().iter().rev());
        }
        out
    }

    /// The `nth` header titled `title`.
    fn head(&self, title: &str, nth: usize) -> (NodeId, Node) {
        self.role(Role::ColumnHeader)
            .into_iter()
            .filter(|(_, n)| n.label() == Some(title))
            .nth(nth)
            .unwrap_or_else(|| panic!("no header {title:?}"))
    }

    fn sort_by(&mut self, title: &str) {
        let p = center(&self.head(title, 0).1);
        self.click(p);
        // The pointer leaves the header.
        self.frame(vec![Event::PointerMoved(pos2(5.0, 595.0))]);
    }

    /// The table row whose name holds `text`.
    fn row(&self, text: &str) -> (NodeId, Node) {
        self.role(Role::Row)
            .into_iter()
            .find(|(_, n)| n.label().is_some_and(|l| l.contains(text)))
            .unwrap_or_else(|| panic!("no row {text:?}"))
    }

    /// The first words of the table rows as a screen reader finds them, top to bottom.
    fn shown(&self) -> Vec<String> {
        let mut rows = self.role(Role::Row);
        rows.sort_by(|a, b| top(&a.1).total_cmp(&top(&b.1)));
        rows.iter()
            .map(|(_, n)| {
                let l = n.label().unwrap_or_default();
                let first = l.split(", ").next().unwrap_or_default();
                first.split(": ").nth(1).unwrap_or_default().to_string()
            })
            .collect()
    }

    /// The first words of the table rows in the whole page's copy.
    fn copied_rows(&mut self) -> Vec<String> {
        self.key(Key::A, Modifiers::COMMAND);
        let text = self.copy();
        text.lines()
            .skip_while(|l| !l.starts_with("Name"))
            .skip(1)
            .take_while(|l| !l.is_empty())
            .map(|l| l.split("  ").next().unwrap_or_default().to_string())
            .collect()
    }
}

fn top(n: &Node) -> f64 {
    n.bounds().expect("bounds").y0
}

fn center(n: &Node) -> Pos2 {
    let b = n.bounds().expect("bounds");
    pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}

/// `x` points from the row's left edge, in its middle.
fn in_row(n: &Node, x: f32) -> Pos2 {
    let b = n.bounds().expect("bounds");
    pos2(b.x0 as f32 + x, center(n).y)
}

type Line = (&'static str, &'static str, Option<f64>, &'static str);

const KB: f64 = 1024.0;

/// Sizes whose text sorts differently from their bytes, one not reported and one that isn't a
/// size ("empty"); a serial number in each row, which only some rows have to hide.
const LINES: [Line; 5] = [
    ("Item 10", "9 KB", Some(9.0 * KB), "SER-A"),
    ("item 2", "empty", None, "SER-B"),
    ("Éclair", "10 KB", Some(10.0 * KB), "SER-C"),
    ("zebra", "not reported", None, "SER-D"),
    ("echo", "2 MB", Some(2048.0 * KB), "SER-E"),
];

fn table(lines: &[Line]) -> Table {
    Table::new(
        vec![
            Column::new("Name"),
            Column::new("Size").right().hint("How big it is."),
            Column::new("Serial"),
        ],
        lines
            .iter()
            .map(|(n, s, _, x)| vec![n.to_string(), s.to_string(), x.to_string()])
            .collect(),
    )
    .column_keys(1, lines.iter().map(|l| l.2))
    .private_cell(2, 2)
}

fn page(tables: Vec<Table>) -> Page {
    let mut sections = Vec::new();
    for (n, t) in tables.into_iter().enumerate() {
        sections.push(Section::new(format!("Things {n}")).table(t));
    }
    Page {
        id: "test".into(),
        title: "Test".into(),
        note: None,
        sections,
    }
}

const OWN: [&str; 5] = ["Item 10", "item 2", "Éclair", "zebra", "echo"];
const BY_SIZE: [&str; 5] = ["Item 10", "Éclair", "echo", "item 2", "zebra"];
const BY_SIZE_DOWN: [&str; 5] = ["echo", "Éclair", "Item 10", "item 2", "zebra"];

/// Clicks go ascending, descending, then back to the table's own order; numbers go by value, not
/// by their text; cells without a number come last both ways; the copy follows.
#[test]
fn a_header_cycles_ascending_descending_and_the_tables_own_order() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    assert_eq!(h.shown(), OWN);
    for (want, state) in [
        (BY_SIZE, Some(SortDirection::Ascending)),
        (BY_SIZE_DOWN, Some(SortDirection::Descending)),
        (OWN, None),
    ] {
        h.sort_by("Size");
        assert_eq!(h.shown(), want, "{state:?}");
        assert_eq!(h.copied_rows(), want, "copied, {state:?}");
        assert_eq!(h.head("Size", 0).1.sort_direction(), state);
    }
}

/// Text goes as Windows sorts it for the user: case aside, numbers inside names by value, and
/// (Windows' own keys) accented letters with their plain ones.
#[test]
fn text_columns_sort_as_explorer_sorts_names() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Name");
    let shown = h.shown();
    let at = |s: &str| shown.iter().position(|x| x == s).unwrap();
    assert!(at("item 2") < at("Item 10"), "{shown:?}");
    assert!(at("echo") < at("Item 10"), "{shown:?}");
    #[cfg(windows)]
    assert!(at("Éclair") < at("item 2"), "{shown:?}");
}

/// A click on another column starts it at ascending.
#[test]
fn another_column_starts_at_ascending() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Size");
    h.sort_by("Size");
    h.sort_by("Serial");
    assert_eq!(h.shown(), OWN);
    assert_eq!(
        h.head("Serial", 0).1.sort_direction(),
        Some(SortDirection::Ascending)
    );
    assert_eq!(h.head("Size", 0).1.sort_direction(), None);
}

/// The selected text stays on its row, wherever a sort puts the row, and a header's click
/// doesn't let go of it.
#[test]
fn a_selected_cell_stays_selected_through_a_sort() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    let p = in_row(&h.row("echo").1, 20.0);
    h.double_click(p);
    assert_eq!(h.copy(), "echo");
    for _ in 0..3 {
        h.sort_by("Size");
        assert_eq!(h.copy(), "echo");
    }
}

/// Selected rows stay the selected ones (not whatever comes to lie between them), and are copied
/// in the order shown.
#[test]
fn selected_rows_stay_the_same_rows_and_copy_in_the_order_shown() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    let (from, to) = (h.row("Éclair").1, h.row("echo").1);
    let end = to.bounds().unwrap().x1 as f32 - 3.0;
    h.drag(in_row(&from, 11.0), pos2(end, center(&to).y));
    let rows = |t: &str| -> Vec<String> {
        t.lines()
            .map(|l| l.split("  ").next().unwrap().trim().to_string())
            .collect()
    };
    assert_eq!(rows(&h.copy()), ["Éclair", "zebra", "echo"]);
    h.sort_by("Size");
    assert_eq!(rows(&h.copy()), ["Éclair", "echo", "zebra"]);
    h.sort_by("Size");
    assert_eq!(rows(&h.copy()), ["echo", "Éclair", "zebra"]);
    // A selection made while sorted covers the rows as shown then, and keeps them unsorted.
    let (from, to) = (h.row("echo").1, h.row("Item 10").1);
    h.drag(in_row(&from, 11.0), pos2(end, center(&to).y));
    assert_eq!(rows(&h.copy()), ["echo", "Éclair", "Item 10"]);
    h.sort_by("Size");
    assert_eq!(rows(&h.copy()), ["Item 10", "Éclair", "echo"]);
}

/// New values (a live refresh) keep the sort and are put in its order; a column that appears
/// before the sorted one (the cores' load) doesn't move the sort to another; a selection stays
/// on its row.
#[test]
fn a_refresh_keeps_the_sort_and_orders_the_new_values() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Size");
    let p = in_row(&h.row("Item 10").1, 20.0);
    h.double_click(p);
    let mut lines = LINES;
    lines[0].1 = "5 MB";
    lines[0].2 = Some(5.0 * KB * KB);
    h.page = page(vec![table(&lines)]);
    h.frame(vec![]);
    assert_eq!(h.shown(), ["Éclair", "echo", "Item 10", "item 2", "zebra"]);
    assert_eq!(h.copy(), "Item 10");

    let mut wider = table(&lines);
    wider.columns.insert(1, Column::new("Load").right());
    for (r, row) in wider.rows.iter_mut().enumerate() {
        row.insert(1, format!("{r} %"));
        if let Some(k) = wider.keys.get_mut(r) {
            k.insert(1, Some(r as f64));
        }
    }
    wider.private = vec![(2, 3)];
    h.page = page(vec![wider]);
    h.frame(vec![]);
    assert_eq!(h.shown(), ["Éclair", "echo", "Item 10", "item 2", "zebra"]);
    assert_eq!(h.head("Load", 0).1.sort_direction(), None);
    assert!(h.head("Size", 0).1.sort_direction().is_some());
}

/// Each table has its own sort, and a page shown again after another one still has its own.
#[test]
fn each_table_remembers_its_own_sort() {
    let first = page(vec![table(&LINES), table(&LINES)]);
    let mut h = Harness::new(first.clone());
    h.sort_by("Size");
    let shown = h.shown();
    assert_eq!(shown[..5], BY_SIZE);
    assert_eq!(shown[5..], OWN);
    h.page = Page {
        id: "other".into(),
        ..first.clone()
    };
    h.frame(vec![]);
    assert_eq!(h.shown()[..5], OWN);
    h.page = first;
    h.frame(vec![]);
    assert_eq!(h.shown()[..5], BY_SIZE);
}

/// The selected text is painted on the row it belongs to, wherever the sort puts the row.
#[test]
fn the_selection_is_painted_on_its_row() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    let p = in_row(&h.row("echo").1, 20.0);
    h.double_click(p);
    for order in [BY_SIZE, BY_SIZE_DOWN, OWN] {
        h.sort_by("Size");
        assert_eq!(h.shown()[..5], order);
        let row = h.row("echo").1.bounds().unwrap();
        assert_eq!(h.painted.len(), 1, "{:?}", h.painted);
        let y = f64::from(h.painted[0].center().y);
        assert!(y > row.y0 && y < row.y1, "{:?} {row:?}", h.painted);
    }
}

/// The context menu's "Copy row" copies the row it was opened on, also when a refresh moves the
/// row while the menu is open; an identifying cell is masked in the row it belongs to.
#[test]
fn the_context_menu_copies_the_row_it_was_opened_on() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Size");
    let at = in_row(&h.row("Éclair").1, 200.0);
    h.right_click(at);
    // Éclair becomes the biggest: its row moves down under the open menu.
    let mut lines = LINES;
    lines[2].1 = "7 GB";
    lines[2].2 = Some(7.0 * KB * KB * KB);
    h.page = page(vec![table(&lines)]);
    h.frame(vec![]);
    assert_eq!(h.shown()[2], "Éclair");
    // "Copy value", then "Copy row", 24 points each under 4 of margin.
    h.copied = None;
    h.click(at + vec2(40.0, 4.0 + 24.0 + 12.0));
    let text = h.copied.take().expect("nothing copied");
    let last = text.lines().last().unwrap();
    assert!(
        last.starts_with("Éclair") && last.contains("7 GB"),
        "{text}"
    );
    assert!(last.contains("[hidden]"), "{text}");
}

/// "Copy value" and "Copy row" copy what the menu was opened on in a sorted table, where most rows
/// are shown away from their own place.
#[test]
fn the_context_menu_copies_the_value_and_the_row_of_a_sorted_table() {
    for (name, serial) in [
        ("echo", "SER-E"),
        ("Item 10", "SER-A"),
        ("Éclair", "[hidden]"),
        ("zebra", "SER-D"),
    ] {
        for (item, whole_row) in [(0.0, false), (1.0, true)] {
            let mut h = Harness::new(page(vec![table(&LINES)]));
            h.sort_by("Size");
            h.sort_by("Size");
            assert_eq!(h.shown()[..5], BY_SIZE_DOWN);
            let at = in_row(&h.row(name).1, 20.0);
            h.right_click(at);
            h.copied = None;
            h.click(at + vec2(40.0, 4.0 + 24.0 * item + 12.0));
            let text = h.copied.take().expect("nothing copied");
            if whole_row {
                let last = text.lines().last().unwrap();
                assert!(
                    last.starts_with(name) && last.contains(serial),
                    "{name}: {text}"
                );
            } else {
                assert_eq!(text, name);
            }
        }
    }
}

/// A masked copy hides the cells that belong to a private row, not whichever row lies there.
#[test]
fn a_masked_copy_hides_the_same_cells_when_sorted() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Size");
    h.sort_by("Size");
    h.key(Key::A, Modifiers::COMMAND);
    let text = h.copy();
    assert!(!text.contains("SER-C"), "{text}");
    for (name, serial) in [("Item 10", "SER-A"), ("echo", "SER-E"), ("zebra", "SER-D")] {
        let line = text.lines().find(|l| l.starts_with(name)).unwrap();
        assert!(line.contains(serial), "{text}");
    }
}

/// A screen reader finds the table by its section's name, its headers by their titles with the
/// sort, and its rows by what they say, in the order shown; a row keeps its node when it moves.
#[test]
fn screen_readers_get_the_headers_their_sort_and_the_rows_in_order() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    let tables = h.role(Role::Table);
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].1.label(), Some("Things 0"));
    assert_eq!(tables[0].1.row_count(), Some(5));
    let before = h.row("echo");
    assert_eq!(
        before.1.label(),
        Some("Name: echo, Size: 2 MB, Serial: SER-E")
    );
    assert_eq!(before.1.row_index(), Some(4));
    h.sort_by("Size");
    let after = h.row("echo");
    assert_eq!(before.0, after.0, "the row's node follows it");
    assert_eq!(after.1.row_index(), Some(2));
    // The tree's own order is the order shown.
    let order: Vec<_> = h.role(Role::Row).iter().map(|r| top(&r.1)).collect();
    assert!(order.is_sorted(), "{order:?}");
    let head = h.head("Size", 0).1;
    assert_eq!(head.sort_direction(), Some(SortDirection::Ascending));
    assert_eq!(head.description(), Some("sorted ascending. How big it is."));
    assert_eq!(h.head("Name", 0).1.description(), None);
    // A reader's click sorts, as the mouse's does.
    assert!(head.supports_action(Action::Click));
    let target = h.head("Size", 0).0;
    h.frame(vec![Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            action: Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: target,
            data: None,
        },
    )]);
    h.frame(vec![]);
    assert_eq!(h.shown(), BY_SIZE_DOWN);
}

/// As the shared list's headers: Tab doesn't stop on a header and the keys don't press one; the
/// page's own keys go on working after a header's click.
#[test]
fn headers_are_no_keyboard_stop() {
    let mut h = Harness::new(page(vec![table(&LINES)]));
    h.sort_by("Size");
    let head = h.head("Size", 0);
    assert!(!head.1.supports_action(Action::Focus));
    for _ in 0..12 {
        h.key(Key::Tab, Modifiers::NONE);
        let focus = h.ctx.memory(|m| m.focused());
        assert_ne!(focus.map(|f| f.accesskit_id()), Some(head.0));
    }
    assert_eq!(h.copied_rows(), BY_SIZE);
}

/// A table wider than its card is cut at the frame: so is its last header, whose chevron would
/// otherwise be drawn outside.
#[test]
fn the_headers_of_a_table_wider_than_its_card_end_at_its_frame() {
    let mut wide = table(&LINES);
    for row in &mut wide.rows {
        row[1] = format!("{} {}", row[1], "x".repeat(110));
    }
    let h = Harness::new(page(vec![wide]));
    let frame = h.role(Role::Table)[0].1.bounds().unwrap();
    for (_, head) in h.role(Role::ColumnHeader) {
        let b = head.bounds().unwrap();
        assert!(b.x1 <= frame.x1, "{:?}: {b:?} in {frame:?}", head.label());
    }
}
