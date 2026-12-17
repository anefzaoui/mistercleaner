//! The model, its copy and the selection.

use crate::copy::{self, Piece};
use crate::select::{Caret, Selection};
use crate::*;

/// A small page with every kind of item.
fn fixture() -> Page {
    Page {
        id: "cpu".into(),
        title: "CPU".into(),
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
            Section::new("Cores").table(Table {
                columns: vec![
                    Column::new("Core"),
                    Column::new("Speed").right(),
                    Column::new("Threads"),
                ],
                rows: vec![
                    vec!["0".into(), "3600 MHz".into(), "0, 1".into()],
                    vec!["1".into(), "800 MHz".into(), "2, 3".into()],
                ],
            }),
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
