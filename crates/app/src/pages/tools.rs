//! Tools: Uninstall, Software Updater, Startup and the other tools, one page each.

use egui::{Rect, Ui, pos2, vec2};

pub mod startup;

use super::{bottom_bar, heading, soon};
use crate::list::{self, BarShow, Geometry, List, ListState};
use crate::nav::Page;
use crate::widgets::{self as w};

// Uninstall's button and Drive Wiper's "Wipe" are drawn off, and start nothing.
const _: () = assert!(!crate::abilities::UNINSTALL, "no button uninstalls yet");
const _: () = assert!(!crate::abilities::DELETE_FOR_GOOD, "no button wipes yet");

pub fn tools_page(ui: &mut Ui, r: Rect, pg: Page, st: &mut ListState) {
    heading(ui, r, pg.label, "");
    let cols: &[(&str, f32)] = match pg.id {
        "uninstall" => &[
            ("Programs to Remove", 260.0),
            ("Publisher", 160.0),
            ("Install Date", 90.0),
            ("Size", 70.0),
            ("Version", 80.0),
        ],
        "updater" => &[
            ("Software Name", 260.0),
            ("Installed Version", 130.0),
            ("Latest Version", 130.0),
            ("Publisher", 150.0),
        ],
        "plugins" => &[
            ("Enabled", 70.0),
            ("File", 260.0),
            ("Name", 200.0),
            ("Publisher", 200.0),
        ],
        "restore" => &[("Description", 420.0), ("Date", 200.0)],
        _ => &[],
    };
    let list = Rect::from_min_max(
        r.min + vec2(16.0, 48.0),
        pos2(r.max.x - 16.0, r.max.y - 56.0),
    );
    if !cols.is_empty() {
        w::frame(ui, list);
        let hdr = Rect::from_min_size(list.min + vec2(1.0, 1.0), vec2(list.width() - 2.0, 24.0));
        // The titles sort (#111); the cells light and show the sort between the header's
        // background and its titles.
        let id = egui::Id::unique(("tools-list", pg.id));
        w::list_header_back(ui, hdr);
        let columns: Vec<list::Column> = w::list_header_cells(hdr, cols)
            .into_iter()
            .zip(cols)
            .map(|(rect, &(title, _))| list::Column {
                title,
                rect,
                sortable: true,
            })
            .collect();
        list::header(ui, id, &columns, st);
        w::list_header_titles(ui, hdr, cols);
        let body = Rect::from_min_max(pos2(list.min.x + 1.0, hdr.max.y), list.max - vec2(1.0, 1.0));
        w::list_body(ui, body);
        will_be(ui, body, pg);
        // Nothing listed yet; the list takes the keys and the pointer as every list does.
        let rows = List {
            id,
            label: pg.label,
            geo: Geometry {
                area: body,
                rows: body,
                row_h: 18.0,
                bar: Some((
                    Rect::from_min_max(pos2(body.max.x - list::BAR_W, body.min.y), body.max),
                    BarShow::WhenNeeded,
                )),
            },
            rows: &[],
            levels: &[],
            check_box: &|_, _| None,
            checked: &|_| None,
            name: &|_| String::new(),
            menu: &[],
            take_keys: false,
        };
        list::show(ui, st, &rows, |_, _| {});
        list::dev(ui, st, "tools", id);
    } else {
        w::frame(ui, list);
        w::list_body(ui, list.shrink(1.0));
        will_be(ui, list, pg);
    }
    let bb = bottom_bar(ui, r);
    let label = match pg.id {
        "uninstall" => "Uninstall",
        "updater" => "Update",
        "plugins" => "Disable",
        "analyzer" | "duplicates" => "Search",
        "restore" => "Remove",
        "wiper" => "Wipe",
        _ => "Run",
    };
    w::button(
        ui,
        Rect::from_min_size(pos2(bb.max.x - 136.0, bb.min.y + 6.0), vec2(120.0, 30.0)),
        label,
        true,
        false,
    );
}

/// In the middle of the page's empty list: that it isn't built yet, and what it will do.
fn will_be(ui: &Ui, list: Rect, pg: Page) {
    let words = will_hold(pg.id);
    let c = list.center();
    let top = (c.y - soon::height(words.len()) / 2.0).round();
    soon::centred(ui, c.x, top, words);
}

/// What a page that isn't built yet will do.
fn will_hold(id: &str) -> &'static [&'static str] {
    match id {
        "uninstall" => &["Here you will see the installed programs and remove them."],
        "updater" => &["Here you will see which programs have a newer version, and update them."],
        "plugins" => &["Here you will see your browsers' add-ons, and switch them on and off."],
        "analyzer" => &["Here you will see which files and folders take the most space."],
        "duplicates" => &["Here you will find files that are there more than once."],
        "restore" => &["Here you will see Windows' restore points, and remove old ones."],
        "wiper" => &[
            "Here you will wipe a drive's free space, or a whole drive,",
            "so that what was on it can't be brought back.",
        ],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::TOOLS;

    #[test]
    fn every_page_is_built_or_says_what_it_will_do() {
        for p in TOOLS {
            assert_eq!(will_hold(p.id).is_empty(), p.id == "startup", "{}", p.id);
        }
    }
}
