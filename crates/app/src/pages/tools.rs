//! Tools: Uninstall, Software Updater, Startup and the other tools, one page each.

use egui::{Rect, Ui, pos2, vec2};

pub mod startup;
pub mod winupdate;

use super::{bottom_bar, heading};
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
        w::list_body(ui, body, "Placeholder: nothing listed yet.");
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
        w::list_body(
            ui,
            list.shrink(1.0),
            "Placeholder: this tool's options come here.",
        );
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
