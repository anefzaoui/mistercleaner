//! System Info for people who use a screen reader or only the keys (#130), checked from the
//! outside: the view is run frame by frame without a window, given keys and a reader's requests,
//! and read back through the tree a reader is given and through what it copies. Every page is made
//! up (access_pages.rs).

use std::collections::{HashMap, HashSet};

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, SortDirection, Toggled, TreeId};
use egui::{Event, Key, Modifiers, Rect, pos2, vec2};
use mcl_sysinfo::copy::{self, Piece};
use mcl_sysinfo::{Chip, Column, Item, Page, Row, Section, Table};

use super::access_pages;
use super::sort_tests::Harness;

const NONE: Modifiers = Modifiers::NONE;

fn page(sections: Vec<Section>) -> Page {
    Page {
        id: "test".into(),
        title: "Test page".into(),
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
