//! The model, its copy and the selection.

use crate::copy::{self, Piece};
use crate::select::{Caret, Selection};
use crate::*;

/// A small page with every kind of item.
fn fixture() -> Page {
    Page {
        id: "cpu".into(),
        title: "CPU".into(),
        note: None,
        sections: vec![
            Section::new("Processor")
                .row(Row::new("Name", "Example 8-Core").hint("What the maker calls it."))
                .row(Row::new("Serial number", "ABC-123").private())
                .row(Row::missing("Temperature", NEEDS_DRIVER))
                .chips(
                    "Instruction sets",
                    vec![
                        Chip::plain("SSE4.2"),
                        Chip::plain("AVX2"),
                        Chip::on_off("VT-x", false),
                    ],
                ),
            Section::new("Cores").table(Table::new(
                vec![
                    Column::new("Core"),
                    Column::new("Speed").right(),
                    Column::new("Threads"),
                ],
                vec![
                    vec!["0".into(), "3600 MHz".into(), "0, 1".into()],
                    vec!["1".into(), "800 MHz".into(), "2, 3".into()],
                ],
            )),
        ],
    }
}

const WHOLE: &str = "\
CPU
===

Processor
---------
Name: Example 8-Core
Serial number: ABC-123
Temperature: not available without a driver
Instruction sets: SSE4.2, AVX2, VT-x (off)

Cores
-----
Core     Speed  Threads
0     3600 MHz  0, 1
1      800 MHz  2, 3";

#[test]
fn a_page_copies_as_label_value_lines_under_headings_with_aligned_tables() {
    assert_eq!(copy::page_text(&fixture(), false), WHOLE);
}

#[test]
fn hiding_identifying_details_masks_only_private_values() {
    let text = copy::page_text(&fixture(), true);
    assert!(text.contains("Serial number: [hidden]"), "{text}");
    assert!(!text.contains("ABC-123"));
    assert_eq!(text.replace("[hidden]", "ABC-123"), WHOLE);
}

/// A page with an identifying chip, an identifying cell and a column of them (the Network
/// page's network names and addresses, the RAM page's module serial numbers).
fn private_parts() -> Page {
    Page {
        id: "network".into(),
        title: "Network".into(),
        note: None,
        sections: vec![
            Section::new("Wi-Fi").chips(
                "Networks in range",
                vec![Chip::plain("HomeNet-5G").private(), Chip::plain("802.11ax")],
            ),
            Section::new("Modules").table(
                Table::new(
                    vec![
                        Column::new("Slot"),
                        Column::new("Serial").private(),
                        Column::new("Address"),
                    ],
                    vec![
                        vec!["A1".into(), "SN-0001".into(), "10.0.0.7".into()],
                        vec!["B1".into(), "SN-0002".into(), "none".into()],
                    ],
                )
                .private_cell(0, 2),
            ),
        ],
    }
}

#[test]
fn hiding_identifying_details_masks_private_chips_and_cells() {
    let p = private_parts();
    let shown = copy::page_text(&p, false);
    for fact in ["HomeNet-5G", "SN-0001", "SN-0002", "10.0.0.7"] {
        assert!(shown.contains(fact), "{shown}");
    }
    let hidden = copy::page_text(&p, true);
    assert_eq!(
        hidden,
        "\
Network
=======

Wi-Fi
-----
Networks in range: [hidden], 802.11ax

Modules
-------
Slot  Serial    Address
A1    [hidden]  [hidden]
B1    [hidden]  none"
    );
    // A chip, a cell and a row copied alone are masked too; a heading never is.
    assert_eq!(
        copy::piece_text(&p, Piece::Chip(0, 0, 0), true),
        copy::HIDDEN
    );
    assert_eq!(copy::piece_text(&p, Piece::Chip(0, 0, 1), true), "802.11ax");
    assert_eq!(
        copy::piece_text(&p, Piece::Cell(1, 0, 1, 2), true),
        copy::HIDDEN
    );
    assert_eq!(copy::piece_text(&p, Piece::Cell(1, 0, 2, 2), true), "none");
    assert_eq!(
        copy::piece_text(&p, Piece::Cell(1, 0, 0, 1), true),
        "Serial"
    );
    assert_eq!(
        copy::table_row_text(&p, 1, 0, 2, true),
        "Slot  Serial    Address\nB1    [hidden]  none"
    );
}

#[test]
fn a_selection_inside_a_private_chip_or_cell_copies_masked() {
    let p = private_parts();
    let all = copy::pieces(&p);
    let at = |piece: Piece| all.iter().position(|(q, _)| *q == piece).unwrap();
    // Three characters inside the network's name, then inside a serial number.
    for piece in [Piece::Chip(0, 0, 0), Piece::Cell(1, 0, 1, 1)] {
        let sel = Selection {
            anchor: Caret {
                piece: at(piece),
                char: 1,
            },
            focus: Caret {
                piece: at(piece),
                char: 4,
            },
        };
        assert_eq!(sel.text(&p, true), copy::HIDDEN, "{piece:?}");
        assert_ne!(sel.text(&p, false), copy::HIDDEN, "{piece:?}");
    }
}

#[test]
fn a_section_a_row_a_value_and_a_table_row_copy_alone() {
    let p = fixture();
    assert_eq!(
        copy::section_text(&p, 1, false),
        "Cores\n-----\nCore     Speed  Threads\n0     3600 MHz  0, 1\n1      800 MHz  2, 3"
    );
    assert_eq!(copy::item_text(&p, 0, 0, false), "Name: Example 8-Core");
    assert_eq!(
        copy::item_text(&p, 0, 3, false),
        "Instruction sets: SSE4.2, AVX2, VT-x (off)"
    );
    assert_eq!(
        copy::piece_text(&p, Piece::Value(0, 0), false),
        "Example 8-Core"
    );
    assert_eq!(copy::piece_text(&p, Piece::Value(0, 1), true), copy::HIDDEN);
    assert_eq!(
        copy::table_row_text(&p, 1, 0, 2, false),
        "Core    Speed  Threads\n1     800 MHz  2, 3"
    );
}

#[test]
fn pieces_are_in_reading_order() {
    let p = fixture();
    let all: Vec<Piece> = copy::pieces(&p).into_iter().map(|(p, _)| p).collect();
    assert_eq!(
        &all[..4],
        &[
            Piece::Title,
            Piece::Heading(0),
            Piece::Label(0, 0),
            Piece::Value(0, 0)
        ]
    );
    // 1 title, 2 headings, 3 rows x 2, a chip list's label and 3 chips, 3 x 3 cells.
    assert_eq!(all.len(), 1 + 2 + 6 + 4 + 9);
    assert_eq!(all[13], Piece::Cell(1, 0, 0, 0));
    assert_eq!(*all.last().unwrap(), Piece::Cell(1, 0, 2, 2));
}

#[test]
fn select_all_copies_the_whole_page() {
    let p = fixture();
    let texts: Vec<String> = copy::pieces(&p).into_iter().map(|(_, t)| t).collect();
    let sel = Selection::all(&texts);
    assert_eq!(sel.text(&p, false), WHOLE);
    // Selected backwards, the same.
    let back = Selection {
        anchor: sel.focus,
        focus: sel.anchor,
    };
    assert_eq!(back.text(&p, false), WHOLE);
}

#[test]
fn a_mouse_selection_copies_the_characters_it_covers() {
    let p = fixture();
    // From "8-Core" in the first value to "Seri" in the next label.
    let sel = Selection {
        anchor: Caret::new(3, 8),
        focus: Caret::new(4, 4),
    };
    assert_eq!(sel.text(&p, false), "8-Core\nSeri");
    // From inside the first row's label to the middle of the second value: "label: value".
    let sel = Selection {
        anchor: Caret::new(2, 0),
        focus: Caret::new(5, 3),
    };
    assert_eq!(
        sel.text(&p, false),
        "Name: Example 8-Core\nSerial number: ABC"
    );
    // Across two sections, into the table's header.
    let sel = Selection {
        anchor: Caret::new(11, 0),
        focus: Caret::new(14, 2),
    };
    assert_eq!(sel.text(&p, false), "VT-x (off)\n\nCores\n-----\nCore  Sp");
    // Nothing selected copies nothing.
    assert_eq!(Selection::at(Caret::new(3, 2)).text(&p, false), "");
}

#[test]
fn a_selection_tells_each_piece_its_range() {
    let sel = Selection {
        anchor: Caret::new(5, 2),
        focus: Caret::new(2, 3),
    };
    assert_eq!(sel.range(1, 10), None);
    assert_eq!(sel.range(2, 10), Some(3..10));
    assert_eq!(sel.range(3, 4), Some(0..4));
    assert!(sel.covers(3, 4));
    assert_eq!(sel.range(5, 10), Some(0..2));
    assert_eq!(sel.range(6, 10), None);
    // A caret past a piece's end stops at it.
    let sel = Selection {
        anchor: Caret::new(1, 0),
        focus: Caret::new(1, 99),
    };
    assert_eq!(sel.range(1, 4), Some(0..4));
}

/// A masked page (what a published screenshot shows) has every identifying value hidden: a
/// private row, chip, cell and column; the rest stays.
#[test]
fn a_masked_page_hides_every_identifying_value_and_nothing_else() {
    let m = copy::masked(&private_parts());
    let text = copy::page_text(&m, false);
    assert_eq!(text, copy::page_text(&private_parts(), true));
    let page = copy::masked(&fixture());
    let text = copy::page_text(&page, false);
    assert!(text.contains("Serial number: [hidden]"), "{text}");
    assert!(text.contains("Name: Example 8-Core"), "{text}");
}

#[test]
fn a_table_cell_without_a_fact_says_why_and_still_copies_its_words() {
    let t = Table::new(
        vec![
            Column::new("Port"),
            Column::new("Label"),
            Column::new("Clock"),
        ],
        vec![
            vec!["not reported".into(), "none".into(), "not read".into()],
            vec!["USB".into(), "".into(), "unknown".into()],
            vec!["Serial".into(), "COM A".into(), "?".into()],
        ],
    )
    .source("this PC's firmware");
    assert_eq!(
        t.missing(0, 0).as_deref(),
        Some("Not reported by this PC's firmware.")
    );
    assert_eq!(
        t.missing(0, 1).as_deref(),
        Some("None: this PC's firmware lists nothing here.")
    );
    assert_eq!(t.missing(0, 2).as_deref(), Some("Not read."));
    assert_eq!(t.missing(1, 1).as_deref(), Some("Nothing to show here."));
    assert!(
        t.missing(1, 2)
            .is_some_and(|w| w.starts_with("Unknown: this PC's firmware"))
    );
    assert_eq!(t.missing(2, 2).as_deref(), Some("Not known."));
    // Facts, and places past the table's end, have no reason.
    for (r, c) in [(1, 0), (2, 0), (2, 1), (3, 0), (0, 3)] {
        assert_eq!(t.missing(r, c), None, "({r}, {c})");
    }
    // Without a source, the reason names both.
    let plain = Table::new(vec![Column::new("A")], vec![vec!["not reported".into()]]);
    assert_eq!(
        plain.missing(0, 0).as_deref(),
        Some("Not reported by Windows or the firmware.")
    );
    // Copies keep the words.
    let page = Page {
        id: "x".into(),
        title: "X".into(),
        note: None,
        sections: vec![Section::new("Ports").table(t)],
    };
    let text = copy::page_text(&page, false);
    assert!(text.contains("not reported"), "{text}");
    assert!(text.contains("none"), "{text}");
}

#[test]
fn a_table_cell_can_carry_the_number_it_sorts_by() {
    let t = Table::new(
        vec![Column::new("Cache"), Column::new("Size").right()],
        vec![
            vec!["L1".into(), "48 KB".into()],
            vec!["L2".into(), "2 MB".into()],
            vec!["L3".into(), "not reported".into()],
        ],
    )
    .column_keys(1, [Some(49152.0), Some(2097152.0), None]);
    assert_eq!(t.sort_key(0, 1), Some(49152.0));
    assert_eq!(t.sort_key(1, 1), Some(2097152.0));
    // A cell without a number, a column without keys, and places past the end.
    assert_eq!(t.sort_key(2, 1), None);
    assert_eq!(t.sort_key(0, 0), None);
    assert_eq!(t.sort_key(9, 1), None);
    assert_eq!(t.sort_key(0, 9), None);
    // Keys never reach a copy.
    let page = Page {
        id: "x".into(),
        title: "X".into(),
        note: None,
        sections: vec![Section::new("Caches").table(t)],
    };
    assert!(!copy::page_text(&page, false).contains("49152"));
}

/// A page with an earlier look's values says how old they are, in its copy too.
#[test]
fn old_values_say_how_old_they_are() {
    let note = |s| {
        let p = Page::default().from_before(std::time::Duration::from_secs(s));
        p.note.expect("a note")
    };
    for (seconds, age) in [
        (0, "under a minute ago"),
        (59, "under a minute ago"),
        (60, "1 minute ago"),
        (3599, "59 minutes ago"),
        (3600, "1 hour ago"),
        (86_399, "23 hours ago"),
        (86_400, "1 day ago"),
        (3 * 86_400, "3 days ago"),
    ] {
        assert_eq!(
            note(seconds),
            format!("Values from {age}. Reading again...")
        );
    }
    let page = fixture().from_before(std::time::Duration::from_secs(120));
    let text = crate::copy::page_text(&page, false);
    assert_eq!(
        text.lines().nth(2),
        Some("Values from 2 minutes ago. Reading again...")
    );
    assert!(!crate::copy::section_text(&page, 0, false).contains("ago."));
}
