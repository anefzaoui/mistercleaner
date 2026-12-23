//! What sorting a page's tables needs of the pages (#111): a number for each cell of a column
//! that shows numbers, dates or speeds, and rows, private cells, icons and selections that keep
//! together in any order.

use crate::copy::{self, HIDDEN, pieces};
use crate::model::{Item, Page, Table};
use crate::order::{Orders, Picked};
use crate::os::hotfix_day;
use crate::pci;
use crate::select::{Caret, Selection};
use crate::{Column, Row, Section};

/// Rows named a to e with numbers, one without; a private cell and an icon each on one row.
fn table() -> Table {
    Table::new(
        vec![
            Column::new("Name"),
            Column::new("Number").right(),
            Column::new("Serial"),
        ],
        ["a", "b", "c", "d", "e"]
            .iter()
            .map(|n| vec![n.to_string(), format!("{n}1"), format!("s-{n}")])
            .collect(),
    )
    .column_keys(1, [Some(1.0), None, Some(3.0), Some(4.0)])
    .icons(vec![None, Some("icon-b".into())])
    .private_cell(1, 2)
}

fn page() -> Page {
    Page {
        id: "p".into(),
        title: "Page".into(),
        note: None,
        sections: vec![
            Section::new("Facts").row(Row::new("One", "1")),
            Section::new("Things")
                .row(Row::new("Count", "5"))
                .table(table())
                .row(Row::new("After", "x")),
        ],
    }
}

fn orders(rows: &[usize]) -> Orders {
    let mut o = Orders::default();
    o.set(1, 1, rows.to_vec());
    o
}

/// Every order of five rows.
fn all_orders() -> Vec<Vec<usize>> {
    let mut out = vec![vec![]];
    for _ in 0..5 {
        out = out
            .iter()
            .flat_map(|o: &Vec<usize>| {
                (0..5)
                    .filter(|r| !o.contains(r))
                    .map(|r| [o.clone(), vec![r]].concat())
                    .collect::<Vec<_>>()
            })
            .collect();
    }
    out
}

#[test]
fn what_belongs_to_a_row_moves_with_it() {
    let own = table();
    for rows in all_orders() {
        let t = own.reordered(&rows);
        for (place, &r) in rows.iter().enumerate() {
            assert_eq!(t.rows[place], own.rows[r]);
            assert_eq!(t.icon(place), own.icon(r));
            for c in 0..3 {
                assert_eq!(t.sort_key(place, c), own.sort_key(r, c));
                assert_eq!(t.is_private(place, c), own.is_private(r, c));
                assert_eq!(t.missing(place, c), own.missing(r, c));
            }
        }
    }
}

/// To the order shown and back is the same piece, for every piece and every order.
#[test]
fn a_piece_goes_to_the_order_shown_and_back() {
    let p = page();
    for rows in all_orders() {
        let o = orders(&rows);
        let shown = pieces(&o.shown(&p));
        for (piece, text) in pieces(&p) {
            let there = o.shown_piece(piece);
            assert_eq!(o.own(there), piece);
            let found = shown.iter().find(|(q, _)| *q == there).unwrap();
            assert_eq!(found.1, text, "{rows:?}");
        }
    }
}

/// A selection covers the same text in every order, and nothing else.
#[test]
fn a_selection_keeps_its_text_in_every_order() {
    let p = page();
    let own = Orders::default();
    let all = pieces(&p);
    // From the middle of "Count"'s label to row c's name: the header, and rows a and b.
    let end = all.iter().position(|(_, t)| t == "c").unwrap();
    let start = all.iter().position(|(_, t)| t == "Count").unwrap();
    let picked = Picked::new(
        Selection {
            anchor: Caret::new(start, 2),
            focus: Caret::new(end, 1),
        },
        &own,
    );
    let words = |text: &str| {
        let mut w: Vec<String> = text.split_whitespace().map(String::from).collect();
        w.sort();
        w
    };
    let before = words(&picked.text(&p, &own, false));
    assert!(before.contains(&"s-b".to_string()) && !before.contains(&"s-c".to_string()));
    for rows in all_orders() {
        let o = orders(&rows);
        let shown = o.shown(&p);
        assert_eq!(words(&picked.text(&shown, &o, false)), before, "{rows:?}");
        // Extended from here, its ends are the same characters.
        let again = picked.rebased(&shown, &o);
        let at = pieces(&shown);
        assert_eq!(at[again.sel.anchor.piece].1, "Count");
        assert_eq!(at[again.sel.focus.piece].1, "c");
        assert_eq!(again.sel.focus.char, 1);
    }
}

#[test]
fn a_masked_copy_hides_the_private_row_wherever_it_is() {
    for rows in all_orders() {
        let text = copy::page_text(&orders(&rows).shown(&page()), true);
        let line = text.lines().find(|l| l.starts_with("b ")).unwrap();
        assert!(line.contains(HIDDEN), "{text}");
        assert_eq!(text.matches(HIDDEN).count(), 1, "{text}");
    }
}

/// Dates by the day, also those Windows gives in another form.
#[test]
fn update_dates_sort_by_their_day() {
    let day = |s: &str| hotfix_day(&crate::os::hotfix_date(s));
    assert!(day("9/30/2025") < day("10/1/2025"));
    assert!(day("12/31/2024") < day("1/1/2025"));
    assert_eq!(day("01cbc0d9cd994000"), day("1/31/2011"));
    assert_eq!(day("soon"), None);
    assert_eq!(day("2025-1-1-1"), None);
    assert_eq!(hotfix_day(""), None);
}

/// PCI Express links by what they carry now; a device without a link has no number.
#[test]
fn links_sort_by_their_speed() {
    let link = |l: Option<(u32, u32)>| {
        pci::link_rate(&pci::Device {
            link: l,
            ..pci::Device::default()
        })
    };
    let order = [(1, 1), (3, 1), (2, 4), (4, 4), (3, 16), (5, 16)];
    for w in order.windows(2) {
        assert!(link(Some(w[0])) < link(Some(w[1])), "{w:?}");
    }
    assert!(link(Some((1, 1))).is_some());
    assert_eq!(link(None), None);
    assert_eq!(link(Some((99, 1))), None);
}

/// In every table of `page`, a column that lines up on the right (numbers) has a number for each
/// cell that has a fact.
pub(crate) fn number_columns_have_their_numbers(page: &Page) {
    for sec in &page.sections {
        for item in &sec.items {
            let Item::Table(t) = item else { continue };
            for (c, col) in t.columns.iter().enumerate().filter(|(_, c)| c.right) {
                for (r, row) in t.rows.iter().enumerate() {
                    if t.missing(r, c).is_none() && row[c] != "empty" {
                        assert!(
                            t.sort_key(r, c).is_some(),
                            "{}: {} has no number for {:?}",
                            sec.title,
                            col.title,
                            row[c]
                        );
                    }
                }
            }
        }
    }
}
