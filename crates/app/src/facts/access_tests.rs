//! System Info for people who use a screen reader or only the keys (#130), checked from the
//! outside: the view is run frame by frame without a window, given keys and a reader's requests,
//! and read back through the tree a reader is given and through what it copies. Every page is made
//! up (access_pages.rs).

use std::collections::{HashMap, HashSet};

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, SortDirection, Toggled, TreeId};
use egui::{Event, Key, Modifiers, Rect, pos2, vec2};
use mcl_sysinfo::copy::{self, Piece};
use mcl_sysinfo::summary::Got;
use mcl_sysinfo::{Chip, Column, Item, Page, Row, Section, Table, storage_page};

use super::access_pages;
use super::sort_tests::Harness;

const NONE: Modifiers = Modifiers::NONE;

fn page(sections: Vec<Section>) -> Page {
    Page {
        id: "test".into(),
        title: "Test page".into(),
        note: None,
        sections,
    }
}

/// One of each kind of item.
fn mixed() -> Page {
    page(vec![
        Section::new("Memory")
            .row(
                Row::new("In use", "12 GB of 32 GB")
                    .bar(0.38)
                    .hint("What programs use now."),
            )
            .row(Row::new("Load", "37 %").bar(0.37))
            .row(Row::missing("Temperature", "not asked: the drive sleeps"))
            .row(Row::new("Serial number", "ID-1234").private())
            .row(Row::new("DNS servers", "ID-a, ID-b").private_as("2 [hidden]"))
            .row(Row::new("Receiving", "at most 8 MB/s").trend(vec![1.0, 0.25]))
            .row(Row::new("Processor", "Example").link("cpu")),
        Section::new("Slots")
            .chips(
                "Features",
                vec![
                    Chip::plain("SSE").hint("Vector sums."),
                    Chip::on_off("AVX", false),
                    Chip::plain("ID-net").private(),
                ],
            )
            .table(
                Table::new(
                    vec![
                        Column::new("Slot"),
                        Column::new("Size").right().hint("How much it holds."),
                        Column::new("Serial number").private(),
                    ],
                    vec![
                        vec!["2".into(), "16 GB".into(), "ID-s2".into()],
                        vec!["1".into(), "not reported".into(), "ID-s1".into()],
                    ],
                )
                .column_keys(1, [Some(16.0), None])
                .source("this PC's firmware"),
            )
            .row(Row::new("After", "the table")),
        Section::new("More").row(Row::new("Deep", "down")).closed(),
    ])
}

/// A page longer than the view.
fn long(rows: usize) -> Page {
    let mut s = Section::new("Long");
    for n in 0..rows {
        s = s.row(Row::new(format!("Fact {n}"), format!("value {n}")));
    }
    page(vec![s])
}

impl Harness {
    /// The one node of `role` a reader names `name`.
    fn named(&self, role: Role, name: &str) -> (NodeId, Node) {
        let all = self.role(role);
        let mut found: Vec<_> = all
            .iter()
            .filter(|(_, n)| n.label() == Some(name))
            .cloned()
            .collect();
        let names: Vec<_> = all.iter().filter_map(|(_, n)| n.label()).collect();
        assert_eq!(found.len(), 1, "{role:?} {name:?} among {names:?}");
        found.remove(0)
    }

    fn node(&self, id: NodeId) -> &Node {
        let found = self.nodes.iter().find(|(i, _)| *i == id);
        &found.expect("a node of the tree").1
    }

    /// The name of what a reader says has the focus: the focused node, or the part of it that is
    /// active.
    fn said(&self) -> String {
        let focus = self.node(self.focus.expect("a focus"));
        let at = focus.active_descendant().map_or(focus, |d| self.node(d));
        at.label().unwrap_or_default().to_string()
    }

    /// A reader's request.
    fn ask(&mut self, action: Action, target_node: NodeId) {
        self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]);
        self.frame(vec![]);
    }

    /// Tab until the page itself has the keys.
    fn tab_to_page(&mut self) {
        for _ in 0..6 {
            self.key(Key::Tab, NONE);
            self.frame(vec![]);
            if self.view_has_keys() {
                return;
            }
        }
        panic!("Tab doesn't reach the page");
    }

    fn view_has_keys(&self) -> bool {
        let focused = self.ctx.memory(|m| m.focused());
        let view = self.view.id;
        focused.is_some() && focused == view
    }

    fn press(&mut self, key: Key) {
        self.key(key, NONE);
        self.frame(vec![]);
    }

    /// Everything the tree says, in one text.
    fn tree(&self) -> String {
        format!("{:?}", self.nodes)
    }
}

/// Every private text of `p`.
fn secrets(p: &Page) -> Vec<String> {
    let mut out = Vec::new();
    for item in p.sections.iter().flat_map(|s| &s.items) {
        match item {
            Item::Row(r) if r.private && !r.missing => out.push(r.value.clone()),
            Item::Row(_) => {}
            Item::Chips(c) => {
                let private = c.chips.iter().filter(|c| c.private);
                out.extend(private.map(|c| c.text.clone()));
            }
            Item::Table(t) => {
                for r in 0..t.rows.len() {
                    for c in 0..t.columns.len() {
                        if t.is_private(r, c) && t.missing(r, c).is_none() {
                            out.push(t.rows[r][c].clone());
                        }
                    }
                }
            }
        }
    }
    out
}

/// A text as it reads inside the tree's `Debug` output.
fn quoted(s: &str) -> String {
    let q = format!("{s:?}");
    q[1..q.len() - 1].to_string()
}

#[test]
fn a_fact_is_one_item_with_its_label_its_value_and_its_bar() {
    let h = Harness::new(mixed());
    let (_, n) = h.named(Role::ListItem, "In use: 12 GB of 32 GB, 38 %");
    assert_eq!(n.description(), Some("What programs use now."));
    // Its value says the bar's share already.
    h.named(Role::ListItem, "Load: 37 %");
    h.named(
        Role::ListItem,
        "Receiving: at most 8 MB/s, now 25 % of its highest",
    );
    h.named(Role::ListItem, "Features: SSE, AVX (off), ID-net");
    let (_, link) = h.named(Role::ListItem, "Processor: Example");
    assert!(link.supports_action(Action::Click));
}

#[test]
fn a_fact_without_a_value_says_why() {
    let h = Harness::new(mixed());
    h.named(Role::ListItem, "Temperature: not asked: the drive sleeps");
}

#[test]
fn sections_are_buttons_that_fold_and_name_the_list_of_their_facts() {
    let mut h = Harness::new(mixed());
    let (id, n) = h.named(Role::Button, "Memory");
    assert_eq!(n.is_expanded(), Some(true));
    assert_eq!(h.named(Role::Button, "More").1.is_expanded(), Some(false));
    let (_, list) = h.named(Role::List, "Memory");
    assert_eq!(list.children().len(), 7);
    // Windows asks the number of what holds them.
    assert_eq!(list.size_of_set(), Some(7));
    let first = h.node(list.children()[0]);
    assert_eq!(first.position_in_set(), Some(0));
    let (_, chips) = h.named(Role::ListItem, "Features: SSE, AVX (off), ID-net");
    assert_eq!(chips.size_of_set(), Some(3));
    let last = h.node(chips.children()[2]);
    assert_eq!(
        (last.position_in_set(), last.size_of_set()),
        (Some(2), None)
    );
    h.ask(Action::Click, id);
    assert_eq!(h.named(Role::Button, "Memory").1.is_expanded(), Some(false));
    assert!(!h.tree().contains("12 GB of 32 GB"));
    let (id, _) = h.named(Role::Button, "More");
    h.ask(Action::Expand, id);
    h.named(Role::ListItem, "Deep: down");
}

/// What is read aloud comes in the order it is drawn: headings, facts, tables, the facts after.
#[test]
fn the_tree_reads_from_top_to_bottom() {
    let h = Harness::new(mixed());
    let mut order: Vec<(f64, String)> = Vec::new();
    for (_, n) in h
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Test page"))
    {
        for c in n.children() {
            let c = h.node(*c);
            order.push((c.bounds().expect("bounds").y0, c.label().unwrap().into()));
        }
    }
    let names: Vec<&str> = order.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "Memory", "Memory", "Slots", "Slots", "Slots", "Slots", "More"
        ]
    );
    assert!(order.is_sorted_by(|a, b| a.0 <= b.0), "{order:?}");
}

#[test]
fn a_tables_rows_have_cells_with_their_columns_names() {
    let h = Harness::new(mixed());
    let (_, table) = h.named(Role::Table, "Slots");
    assert_eq!(
        (table.row_count(), table.column_count()),
        (Some(2), Some(3))
    );
    let (_, row) = h.named(Role::Row, "Slot: 2, Size: 16 GB, Serial number: ID-s2");
    let cells: Vec<&Node> = row.children().iter().map(|c| h.node(*c)).collect();
    let names: Vec<_> = cells.iter().filter_map(|c| c.label()).collect();
    assert_eq!(names, ["Slot: 2", "Size: 16 GB", "Serial number: ID-s2"]);
    for (c, cell) in cells.iter().enumerate() {
        assert_eq!(cell.role(), Role::Cell);
        assert_eq!((cell.row_index(), cell.column_index()), (Some(0), Some(c)));
    }
    // An empty cell gives its reason, not its dash.
    h.named(Role::Cell, "Size: Not reported by this PC's firmware");
    h.named(
        Role::Row,
        "Slot: 1, Size: Not reported by this PC's firmware, Serial number: ID-s1",
    );
    // The headers come first, each with its explanation.
    let first: Vec<Role> = table.children().iter().map(|c| h.node(*c).role()).collect();
    assert_eq!(
        first[..4],
        [
            Role::ColumnHeader,
            Role::ColumnHeader,
            Role::ColumnHeader,
            Role::Row
        ]
    );
    let size = h.named(Role::ColumnHeader, "Size").1;
    assert_eq!(size.description(), Some("How much it holds."));
}

#[test]
fn a_sorted_column_says_so_and_the_rows_follow() {
    let mut h = Harness::new(mixed());
    let (id, _) = h.named(Role::ColumnHeader, "Slot");
    h.ask(Action::Click, id);
    let (_, n) = h.named(Role::ColumnHeader, "Slot");
    assert_eq!(n.sort_direction(), Some(SortDirection::Ascending));
    assert_eq!(n.description(), Some("sorted ascending"));
    let first = &h.role(Role::Row)[0].1;
    assert!(first.label().unwrap().starts_with("Slot: 1,"));
    assert_eq!(first.row_index(), Some(0));
    let (id, _) = h.named(Role::ColumnHeader, "Size");
    h.ask(Action::Click, id);
    let (_, n) = h.named(Role::ColumnHeader, "Size");
    // What the column is stays said.
    assert_eq!(
        n.description(),
        Some("sorted ascending. How much it holds.")
    );
}

/// Each fact's and cell's place, through the tree's own scaling, holds the text drawn for it.
#[test]
fn places_are_right_at_every_display_scale() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut h = Harness::new(mixed());
        h.ctx.set_zoom_factor(scale);
        h.frame(vec![]);
        h.frame(vec![]);
        assert_eq!(h.ctx.pixels_per_point(), scale);
        for (role, name, drawn) in [
            (
                Role::ListItem,
                "In use: 12 GB of 32 GB, 38 %",
                "12 GB of 32 GB",
            ),
            (Role::Cell, "Size: 16 GB", "16 GB"),
            (Role::Cell, "Serial number: ID-s1", "ID-s1"),
            (Role::ColumnHeader, "Size", "Size"),
            (Role::Button, "Slots", "Slots"),
        ] {
            let (id, n) = h.named(role, name);
            let mut place = n.bounds().expect("bounds");
            let mut at = Some(id);
            while let Some(id) = at {
                if let Some(t) = h.node(id).transform() {
                    place = t.transform_rect_bbox(place);
                }
                let up = h.nodes.iter().find(|(_, n)| n.children().contains(&id));
                at = up.map(|(i, _)| *i);
            }
            let (text, _) = h
                .texts
                .iter()
                .find(|(_, t)| t == drawn)
                .unwrap_or_else(|| panic!("{drawn:?} isn't drawn"));
            let text = *text * scale;
            let node = Rect::from_min_max(
                pos2(place.x0 as f32, place.y0 as f32),
                pos2(place.x1 as f32, place.y1 as f32),
            );
            assert!(
                node.expand(1.0).contains_rect(text) && node.height() < 40.0 * scale,
                "{name:?} at {scale}: {node:?}, drawn at {text:?}"
            );
        }
    }
}

/// The switch is about copies: a reader reads what the page shows, and hears that copies leave
/// it out.
#[test]
fn a_private_value_is_read_out_and_not_copied() {
    let mut h = Harness::new(mixed());
    assert!(h.view.hide_private);
    let note = "Copies leave it out while identifying details are hidden in them.";
    for (role, name) in [
        (Role::ListItem, "Serial number: ID-1234"),
        (Role::ListItem, "DNS servers: ID-a, ID-b"),
        (Role::Cell, "Serial number: ID-s2"),
    ] {
        assert_eq!(h.named(role, name).1.description(), Some(note), "{name}");
    }
    h.tab_to_page();
    let mut copies = String::new();
    for _ in 0..20 {
        copies += &h.copy();
        h.press(Key::ArrowDown);
    }
    assert!(copies.contains("In use") && copies.contains("[hidden]"));
    assert!(!copies.contains("ID-"), "{copies}");
    // Off: copies have them too, and nothing says they are left out.
    h.view.hide_private = false;
    h.frame(vec![]);
    assert_eq!(
        h.named(Role::ListItem, "Serial number: ID-1234")
            .1
            .description(),
        None
    );
}

/// A page drawn masked has the values nowhere: not in the tree, not in an explanation, not drawn.
#[test]
fn a_masked_page_has_no_private_value_anywhere() {
    let mut pages = access_pages::all();
    pages.push(mixed());
    let mut looked = 0;
    for p in pages {
        let hidden = secrets(&p);
        looked += hidden.len();
        let open = copy::page_text(&p, true);
        let mut h = Harness::new(p);
        h.view.demo.open = true;
        h.view.demo.mask = true;
        h.frame(vec![]);
        h.tab_to_page();
        // Each stop in turn: what it says is held while it has the focus.
        let mut tree = h.tree();
        for _ in 0..h.nodes.len() {
            h.press(Key::ArrowDown);
            tree += &h.said();
            for (_, t) in &h.texts {
                tree += t;
            }
        }
        for s in hidden {
            // A word the page also shows openly ("none") hides nothing.
            if !open.contains(&s) {
                assert!(!tree.contains(&quoted(&s)), "{}: {s:?}", h.page.id);
            }
        }
    }
    assert!(looked > 30, "only {looked} private values were looked for");
}

/// On every page, Network and Storage included, each fact, chip and cell is in the tree.
#[test]
fn every_page_is_read_whole() {
    for p in access_pages::all() {
        let id = p.id.clone();
        let mut h = Harness::new(p);
        h.view.demo.open = true;
        h.frame(vec![]);
        let names: HashSet<String> = h
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().map(str::to_string))
            .collect();
        let facts: usize = h.page.sections.iter().map(|s| s.items.len()).sum();
        assert!(facts >= 5, "{id} has only {facts} facts");
        for s in &h.page.sections {
            assert!(names.contains(&s.title), "{id}: {}", s.title);
            for item in &s.items {
                match item {
                    Item::Row(r) => {
                        let start = format!("{}: {}", r.label, r.value);
                        let found = names.iter().any(|n| n.starts_with(start.trim_end()));
                        assert!(found, "{id}: {start}");
                    }
                    Item::Chips(c) => {
                        for chip in &c.chips {
                            assert!(names.contains(&chip.copy_text()), "{id}: {chip:?}");
                        }
                    }
                    Item::Table(t) => {
                        for (r, row) in t.rows.iter().enumerate() {
                            for (c, cell) in row.iter().enumerate() {
                                let why = t.missing(r, c);
                                let text = why.as_deref().unwrap_or(cell).trim_end_matches('.');
                                let name = format!("{}: {text}", t.columns[c].title);
                                assert!(names.contains(&name), "{id}: {name}");
                            }
                        }
                    }
                }
            }
        }
        // One node for each thing: no id is used twice.
        let ids: HashSet<NodeId> = h.nodes.iter().map(|(i, _)| *i).collect();
        assert_eq!(ids.len(), h.nodes.len(), "{id}");
        let mut seen = HashMap::new();
        for (up, n) in &h.nodes {
            for c in n.children() {
                assert_eq!(seen.insert(*c, *up), None, "{id}: a node in two places");
            }
        }
    }
}

/// A volume's BitLocker state is read as the page has it, and where there is none, why.
#[test]
fn each_bitlocker_row_says_its_state_or_why_there_is_none() {
    let made_up = crate::pages::storage_demo::with_bitlocker();
    let mut h = Harness::new(storage_page::page(Got::Read(&made_up)));
    h.view.demo.open = true;
    h.frame(vec![]);
    let items = h.page.sections.iter().flat_map(|s| &s.items);
    let rows: Vec<Row> = items
        .filter_map(|i| match i {
            Item::Row(r) if r.label == "BitLocker" => Some(r.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(rows.len(), made_up.volumes.as_ref().map_or(0, Vec::len));
    assert!(rows.iter().any(|r| r.missing) && rows.iter().any(|r| !r.missing));
    for r in &rows {
        assert!(!r.value.is_empty());
        let (_, node) = h.named(Role::ListItem, &format!("BitLocker: {}", r.value));
        assert_eq!(node.description(), r.hint.as_deref(), "{}", r.value);
    }
}

/// A live value changes every second; the fact that has the focus keeps its words, since some
/// readers speak each change of it. Space, or coming back, says it afresh.
#[test]
fn a_live_value_doesnt_talk_by_itself() {
    let load = |n: u32| {
        page(vec![
            Section::new("Now")
                .row(Row::new("Load", format!("{n} %")).bar(n as f32 / 100.0))
                .row(Row::new("Clock", format!("{n} MHz"))),
        ])
    };
    let mut h = Harness::new(load(10));
    h.tab_to_page();
    h.press(Key::ArrowDown);
    assert_eq!(h.said(), "Load: 10 %");
    for n in 11..15 {
        h.page = load(n);
        h.frame(vec![]);
        assert_eq!(h.said(), "Load: 10 %");
        // The others are as they are now, for a reader that goes and looks.
        h.named(Role::ListItem, &format!("Clock: {n} MHz"));
    }
    assert!(h.nodes.iter().all(|(_, n)| n.live().is_none()));
    h.press(Key::Space);
    assert_eq!(h.said(), "Load: 14 %");
    h.page = load(20);
    h.press(Key::ArrowDown);
    h.press(Key::ArrowUp);
    assert_eq!(h.said(), "Load: 20 %");
    // A fact that arrives ("reading...") is told once.
    h.page.sections[0].items[0] = Item::Row(Row::missing("Load", "reading..."));
    h.frame(vec![]);
    assert_eq!(h.said(), "Load: reading...");
    h.page = load(30);
    h.frame(vec![]);
    assert_eq!(h.said(), "Load: 30 %");
}

#[test]
fn the_switch_and_the_button_have_names_and_states() {
    let mut h = Harness::new(mixed());
    let (id, n) = h.named(Role::CheckBox, "Hide identifying details in copies");
    assert_eq!(n.toggled(), Some(Toggled::True));
    assert!(
        n.description()
            .is_some_and(|d| d.contains("still shows them"))
    );
    h.ask(Action::Click, id);
    let (_, n) = h.named(Role::CheckBox, "Hide identifying details in copies");
    assert_eq!(n.toggled(), Some(Toggled::False));
    let (id, _) = h.named(Role::Button, "Copy page");
    h.copied = None;
    h.ask(Action::Click, id);
    assert!(h.copied.take().is_some_and(|c| c.contains("ID-1234")));
    // Nothing is left without a name but the window itself.
    for (_, n) in &h.nodes {
        assert!(
            n.label().or(n.value()).is_some()
                || matches!(n.role(), Role::Window | Role::GenericContainer),
            "{n:?}"
        );
    }
}

/// With no screen reader: the keys reach every fact, row, chip and cell, and copy each.
#[test]
fn the_keys_copy_all_that_the_mouse_can() {
    for (reader, hide) in [(false, true), (false, false), (true, true)] {
        let mut h = Harness::with(mixed(), reader);
        h.view.hide_private = hide;
        h.view.demo.open = true;
        h.tab_to_page();
        let mut got: HashSet<String> = HashSet::new();
        for _ in 0..25 {
            let whole = h.copy();
            if !h.view.on_heading() {
                for _ in 0..4 {
                    h.press(Key::ArrowRight);
                    got.insert(h.copy());
                }
                for _ in 0..4 {
                    if h.copy() != whole {
                        h.press(Key::ArrowLeft);
                    }
                }
            }
            got.insert(whole);
            h.press(Key::ArrowDown);
        }
        let p = mixed();
        let mut want: Vec<String> = Vec::new();
        for (s, sec) in p.sections.iter().enumerate() {
            want.push(copy::section_text(&p, s, hide));
            for (i, item) in sec.items.iter().enumerate() {
                match item {
                    Item::Row(_) => want.push(copy::item_text(&p, s, i, hide)),
                    Item::Chips(c) => {
                        want.push(copy::item_text(&p, s, i, hide));
                        for k in 0..c.chips.len() {
                            want.push(copy::piece_text(&p, Piece::Chip(s, i, k), hide));
                        }
                    }
                    Item::Table(t) => {
                        for r in 0..=t.rows.len() {
                            want.push(copy::table_row_text(&p, s, i, r, hide));
                            for c in 0..t.columns.len() {
                                want.push(copy::piece_text(&p, Piece::Cell(s, i, r, c), hide));
                            }
                        }
                    }
                }
            }
        }
        for w in want {
            assert!(
                got.contains(&w),
                "reader {reader}, hide {hide}: {w:?} not in {got:?}"
            );
        }
    }
}

/// The page is one stop for Tab: the switch, Copy page, Save, the page.
#[test]
fn tab_stops_once_at_the_page() {
    let mut h = Harness::with(mixed(), false);
    let mut stops = Vec::new();
    for _ in 0..7 {
        h.key(Key::Tab, NONE);
        h.frame(vec![]);
        stops.push(h.ctx.memory(|m| m.focused()));
    }
    let different: HashSet<_> = stops.iter().flatten().collect();
    assert_eq!(different.len(), 4, "{stops:?}");
}

#[test]
fn the_keys_fold_open_sort_and_follow_links() {
    let mut h = Harness::new(mixed());
    h.tab_to_page();
    assert_eq!(h.said(), "Memory");
    for (key, open) in [
        (Key::ArrowLeft, false),
        (Key::ArrowRight, true),
        (Key::Enter, false),
        (Key::Space, true),
    ] {
        h.press(key);
        assert_eq!(
            h.named(Role::Button, "Memory").1.is_expanded(),
            Some(open),
            "{key:?}"
        );
        assert_eq!(h.said(), "Memory");
    }
    // From a fact, Left goes to its section.
    h.press(Key::ArrowDown);
    h.press(Key::ArrowDown);
    assert_eq!(h.said(), "Load: 37 %");
    h.press(Key::ArrowLeft);
    assert_eq!(h.said(), "Memory");
    // Enter follows a link.
    for _ in 0..7 {
        h.press(Key::ArrowDown);
    }
    assert_eq!(h.said(), "Processor: Example");
    h.key(Key::Enter, NONE);
    assert_eq!(h.opened.as_deref(), Some("cpu"));
    // Enter on a table's header sorts by it, as its click does.
    for _ in 0..3 {
        h.press(Key::ArrowDown);
    }
    assert_eq!(h.said(), "Slots");
    h.press(Key::ArrowRight);
    assert_eq!(h.said(), "Slot");
    h.press(Key::Enter);
    let slot = h.named(Role::ColumnHeader, "Slot").1;
    assert_eq!(slot.sort_direction(), Some(SortDirection::Ascending));
    // Down keeps the column; the row is the one shown there.
    h.press(Key::ArrowDown);
    assert_eq!(h.said(), "Slot: 1");
    h.press(Key::ArrowRight);
    assert_eq!(h.said(), "Size: Not reported by this PC's firmware");
}

#[test]
fn the_keys_keep_their_place_in_view() {
    for reader in [true, false] {
        let mut h = Harness::with(long(200), reader);
        h.tab_to_page();
        for (key, shown, gone) in [
            (Key::End, "value 199", "value 0"),
            (Key::Home, "value 0", "value 199"),
            (Key::PageDown, "value 23", "value 199"),
        ] {
            h.press(key);
            let drawn = |t: &str| h.texts.iter().any(|(_, x)| x == t);
            assert!(drawn(shown) && !drawn(gone), "{key:?}, reader {reader}");
        }
    }
}

/// Facts out of view are told too, and come into view when a reader asks.
#[test]
fn a_reader_reaches_what_is_out_of_view() {
    let mut h = Harness::new(long(200));
    let (id, n) = h.named(Role::ListItem, "Fact 150: value 150");
    assert!(n.supports_action(Action::ScrollIntoView));
    let drawn = |h: &Harness| h.texts.iter().any(|(_, x)| x == "value 150");
    assert!(!drawn(&h));
    h.ask(Action::ScrollIntoView, id);
    assert!(drawn(&h));
    let (id, _) = h.named(Role::ListItem, "Fact 3: value 3");
    h.ask(Action::Focus, id);
    assert_eq!(h.said(), "Fact 3: value 3");
    assert!(h.view_has_keys() && !drawn(&h));
}

/// A table's headers sort for a reader also while they are scrolled out of view.
#[test]
fn a_header_out_of_view_still_sorts() {
    let rows = (0..10).map(|n| vec![format!("row {n}")]).collect();
    let mut p = long(100);
    let table = Table::new(vec![Column::new("Name")], rows);
    p.sections.insert(0, Section::new("Some").table(table));
    let mut h = Harness::new(p);
    h.tab_to_page();
    h.press(Key::End);
    let (id, head) = h.named(Role::ColumnHeader, "Name");
    assert!(head.bounds().expect("bounds").y1 < 0.0, "it is out of view");
    h.ask(Action::Click, id);
    let (_, head) = h.named(Role::ColumnHeader, "Name");
    assert_eq!(head.sort_direction(), Some(SortDirection::Ascending));
}

/// A table of thousands of rows costs no more than one of a few hundred.
#[test]
fn a_long_table_reaches_the_rows_around_the_view() {
    let rows = (0..5000).map(|n| vec![format!("row {n}")]).collect();
    let mut h = Harness::new(page(vec![
        Section::new("Many").table(Table::new(vec![Column::new("Name")], rows)),
    ]));
    assert!(h.role(Role::Row).len() <= 300);
    assert_eq!(h.named(Role::Table, "Many").1.row_count(), Some(5000));
    h.tab_to_page();
    h.press(Key::End);
    assert_eq!(h.said(), "Name: row 4999");
    let last = h.role(Role::Row).pop().expect("rows").1;
    assert_eq!(last.row_index(), Some(4999));
    // The wheel goes far away: the row that has the focus stays, with no more than the others.
    h.view.scroll = 0.0;
    h.frame(vec![]);
    let rows = h.role(Role::Row);
    assert_eq!(rows[0].1.row_index(), Some(0), "the view is at the top");
    assert!(rows.len() <= 301, "{}", rows.len());
    assert_eq!(h.said(), "Name: row 4999");
}

#[test]
fn the_menu_opens_and_works_with_the_keys() {
    for (key, mods) in [(Key::F10, Modifiers::SHIFT), (Key::Menu, NONE)] {
        let mut h = Harness::new(mixed());
        h.tab_to_page();
        h.press(Key::ArrowDown);
        h.key(key, mods);
        h.frame(vec![]);
        assert_eq!(h.role(Role::Menu).len(), 1);
        assert_eq!(h.said(), "Copy value");
        h.press(Key::ArrowDown);
        assert_eq!(h.said(), "Copy row");
        h.copied = None;
        h.press(Key::Enter);
        assert_eq!(h.copied.take(), Some(copy::item_text(&mixed(), 0, 0, true)));
        assert!(h.role(Role::Menu).is_empty(), "it closed");
        assert!(h.view_has_keys());
        assert_eq!(h.said(), "In use: 12 GB of 32 GB, 38 %");
        // Up from the first item goes to the last, past the line between them.
        h.key(key, mods);
        h.press(Key::ArrowUp);
        assert_eq!(h.said(), "Select all");
        h.press(Key::ArrowUp);
        assert_eq!(h.said(), "Save page...");
        h.press(Key::Escape);
        assert!(h.role(Role::Menu).is_empty());
        // Tab leaves the page, and its menu goes too.
        h.key(key, mods);
        h.frame(vec![]);
        assert_eq!(h.role(Role::Menu).len(), 1);
        h.press(Key::Tab);
        assert!(h.role(Role::Menu).is_empty());
        assert!(!h.view_has_keys());
    }
}

/// Space on a value that is still the same: its words stay, so it is announced, each time anew,
/// and only for a moment. One that changed has new words, and isn't said twice.
#[test]
fn space_says_a_value_again() {
    let load = |n: u32| {
        page(vec![
            Section::new("Live").row(Row::new("Load", format!("{n} %"))),
        ])
    };
    let announced = |h: &Harness| -> Vec<(NodeId, String)> {
        let live = h.nodes.iter().filter(|(_, n)| n.live().is_some());
        live.map(|(id, n)| (*id, n.value().unwrap_or_default().to_string()))
            .collect()
    };
    let mut h = Harness::new(load(10));
    h.tab_to_page();
    h.press(Key::ArrowDown);
    assert!(announced(&h).is_empty());
    h.press(Key::Space);
    let first = announced(&h);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "Load: 10 %");
    h.press(Key::Space);
    let second = announced(&h);
    assert_eq!(second.len(), 1);
    assert_ne!(second[0].0, first[0].0, "a new one, which a reader says");
    for _ in 0..90 {
        h.frame(vec![]);
    }
    assert!(announced(&h).is_empty(), "gone after a moment");
    h.page = load(11);
    h.press(Key::Space);
    assert_eq!(h.said(), "Load: 11 %");
    assert!(announced(&h).is_empty(), "its new words say it");
}

/// The wheel and a selection made by dragging work as before while the page has the keys, and
/// Ctrl+C copies the selection first.
#[test]
fn the_wheel_and_the_dragged_selection_stay_as_they_were() {
    let mut h = Harness::with(long(200), false);
    h.tab_to_page();
    let place = |h: &Harness, t: &str| {
        let found = h.texts.iter().find(|(_, x)| x == t);
        found.unwrap_or_else(|| panic!("{t:?} isn't drawn")).0
    };
    let (a, b) = (place(&h, "value 2"), place(&h, "value 4"));
    h.drag(
        a.left_center() + vec2(1.0, 0.0),
        b.right_center() - vec2(1.0, 0.0),
    );
    let picked = h.copy();
    assert!(picked.contains("value 3"), "{picked:?}");
    let before = place(&h, "value 5").min.y;
    h.frame(vec![
        Event::PointerMoved(pos2(300.0, 300.0)),
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: NONE,
        },
    ]);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    let after = place(&h, "value 5").min.y;
    assert!((before - after - 60.0).abs() < 2.0, "{before} to {after}");
    assert_eq!(h.copy(), picked, "the selection stays");
    // Let go: Ctrl+C copies the line the keys are on.
    h.press(Key::Escape);
    h.press(Key::Home);
    h.press(Key::ArrowDown);
    assert_eq!(h.copy(), copy::item_text(&h.page, 0, 0, true));
    // A click moves the keys' place to the line clicked.
    let at = place(&h, "value 7").center();
    h.click(at);
    h.press(Key::ArrowDown);
    assert_eq!(h.copy(), copy::item_text(&h.page, 0, 8, true));
}

/// The place stays on its fact when others come before it, and on its row through a sort.
#[test]
fn the_place_stays_on_its_fact() {
    let mut h = Harness::new(mixed());
    h.tab_to_page();
    h.press(Key::ArrowDown);
    h.press(Key::ArrowDown);
    let mut p = mixed();
    p.sections[0]
        .items
        .insert(0, Item::Row(Row::new("New", "fact")));
    h.page = p;
    h.frame(vec![]);
    assert_eq!(h.said(), "Load: 37 %");
    // Not only its words: what is copied is that fact.
    assert_eq!(h.copy(), copy::item_text(&h.page, 0, 2, true));
    let (id, _) = h.named(Role::Row, "Slot: 2, Size: 16 GB, Serial number: ID-s2");
    h.ask(Action::Focus, id);
    // A reader's sort: the row goes down one place and keeps the focus.
    let (head, _) = h.named(Role::ColumnHeader, "Slot");
    h.ask(Action::Click, head);
    assert_eq!(h.said(), "Slot: 2, Size: 16 GB, Serial number: ID-s2");
    // Its section folded away: the place is the section's heading.
    let (id, _) = h.named(Role::Button, "Slots");
    h.ask(Action::Click, id);
    assert_eq!(h.said(), "Slots");
}

/// What a frame of the page with the most facts costs, without a reader, with the keys, and with
/// a reader. Run by hand: `cargo test -p mcl-app speed -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn speed_of_a_page_with_many_facts() {
    let mut rows = Vec::new();
    for n in 0..100 {
        rows.push(vec![
            format!("{n}"),
            format!("Example device {n}"),
            "not reported".into(),
            format!("ID-{n}"),
        ]);
    }
    let columns = ["Bus", "Device", "Driver", "Serial number"];
    let table = Table::new(columns.map(Column::new).into(), rows);
    let mut sections = vec![Section::new("Devices").table(table)];
    for s in 0..10 {
        let mut sec = Section::new(format!("Section {s}"));
        for n in 0..20 {
            sec = sec.row(Row::new(format!("Fact {n}"), format!("{n} GB of 32 GB")).bar(0.3));
        }
        sections.push(sec);
    }
    for (what, reader, keys) in [
        ("nobody listening", false, false),
        ("the page has the keys", false, true),
        ("a screen reader", true, false),
        ("a screen reader and the keys", true, true),
    ] {
        let mut h = Harness::with(page(sections.clone()), reader);
        if keys {
            for _ in 0..3 {
                h.press(Key::Tab);
            }
        }
        // The first frames, and those after a while.
        for (from, frames) in [("first", 200), ("next", 1000), ("last", 200)] {
            let mut times: Vec<f64> = (0..frames)
                .map(|_| {
                    let start = std::time::Instant::now();
                    h.frame(vec![]);
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let median = times[frames / 2];
            println!("{what}, {from} {frames} frames: median {median:.2} ms");
        }
    }
}

/// A page of older values says so beside its title, and a reader has all of it. With the longest
/// title and the longest age (and this font, wider than the app's) it stays clear of the check box; "Copied..." takes its place for a moment.
#[test]
fn the_age_of_old_values_is_beside_the_title() {
    let long = "Operating System, longer";
    for (title, seconds) in [
        ("Operating System", 0),
        ("Operating System", 59 * 60),
        ("Operating System", 23 * 3600),
        (long, 0),
    ] {
        let mut p = page(vec![
            Section::new("Memory").row(Row::new("In use", "12 GB")),
        ]);
        p.title = title.into();
        let p = p.from_before(std::time::Duration::from_secs(seconds));
        let note = p.note.clone().expect("a note");
        let mut h = Harness::with(p, true);
        h.frame(vec![]);
        // A label's words are its value.
        let find = |h: &Harness| {
            let mut labels = h.role(Role::Label).into_iter().map(|(_, n)| n);
            labels.find(|n| n.value() == Some(note.as_str()))
        };
        let end = find(&h).expect("the note").bounds();
        let end = end.expect("its place").x1;
        let toggle = h
            .named(Role::CheckBox, "Hide identifying details in copies")
            .1;
        let free = toggle.bounds().expect("its place").x0 - end;
        // This view is 8 px wider than the one in the smallest window.
        assert!(free >= 18.0, "{note:?}: {free} before the check box");
        h.view.flash = Some(("Copied the page".into(), 0.0));
        h.frame(vec![]);
        assert!(find(&h).is_none(), "the note is still there");
    }
}
