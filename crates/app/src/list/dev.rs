//! Development switches for a list's states (debug builds and the `dev` feature only, as
//! `MCL_DATA_DIR`), so a test copy shows them in a screenshot without a mouse or keyboard:
//!
//! - `MCL_LIST=<name>`: the list they apply to (`tree`, `results`, `registry`,
//!   `registry-issues`, `tools`, `startup`, Disk Analyzer's `analyzer-places`, `analyzer-kinds`,
//!   `analyzer-files` and `analyzer-folders`), or a System Info table (`sysinfo-` and its section's title in
//!   lower case with dashes, as `sysinfo-pci-devices`; `-2` after it for the section's second
//!   table), which takes `MCL_LIST_SORT` and `MCL_LIST_HEADER` only;
//! - `MCL_LIST_SELECT=3,5-7`: those rows selected (by their place in the list's own order), the
//!   first one focused;
//! - `MCL_LIST_HOVER=<row>`: that row drawn as under the pointer;
//! - `MCL_LIST_KEYS=marks`: the list has the keys and shows its focus mark, as after a key;
//!   `off`: another control has the keys (the quieter selection);
//! - `MCL_LIST_MENU=1`: the context menu open on the focused row, the list having the keys, as
//!   the keys open it (its first item lit); `MCL_LIST_MENU=2`: as a right-click opens it (none
//!   lit);
//! - `MCL_LIST_TIP=1`: the whole text of the row `MCL_LIST_HOVER` names, if the page cut it;
//! - `MCL_LIST_BOX=x0,y0,x1,y1`: a selection box dragged from (x0, y0) to (x1, y1), in window
//!   points, held there;
//! - `MCL_LIST_SORT=<column>[,desc]`: sorted by that column (counted from 0), ascending unless
//!   `desc`;
//! - `MCL_LIST_HEADER=<column>,hot|pressed`: that column's header drawn as under the pointer or
//!   held.

use egui::{Id, Ui};

use super::{ListState, Look, Marquee, Pick};

fn switch(name: &str) -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Rows as `3,5-7` names them.
fn rows(spec: &str) -> Vec<usize> {
    spec.split(',')
        .filter_map(|part| match part.split_once('-') {
            Some((a, b)) => Some((a.trim().parse().ok()?..=b.trim().parse().ok()?).collect()),
            None => part.trim().parse().ok().map(|r| vec![r]),
        })
        .flatten()
        .collect()
}

/// A sort as `MCL_LIST_SORT` names it: `2` (ascending) or `2,desc`.
fn sort(spec: &str) -> Option<(usize, bool)> {
    let (col, dir) = spec.split_once(',').unwrap_or((spec, "asc"));
    let asc = match dir.trim() {
        "asc" => true,
        "desc" => false,
        _ => return None,
    };
    Some((col.trim().parse().ok()?, asc))
}

/// A header cell's look as `MCL_LIST_HEADER` names it: `1,hot` or `1,pressed`.
fn header(spec: &str) -> Option<(usize, Look)> {
    let (col, look) = spec.split_once(',')?;
    let look = match look.trim() {
        "hot" => Look::Hot,
        "pressed" => Look::Pressed,
        _ => return None,
    };
    Some((col.trim().parse().ok()?, look))
}

/// Applies the switches to list `name` (id `id`, state `st`), after it was drawn this frame.
pub fn dev(ui: &Ui, st: &mut ListState, name: &str, id: Id) {
    if switch("MCL_LIST").as_deref() != Some(name) {
        return;
    }
    // A selection waits for the rows (a list still being filled has none yet).
    let waiting = st.shown.is_empty() && switch("MCL_LIST_SELECT").is_some();
    if !st.dev_done && !waiting {
        st.dev_done = true;
        if let Some(spec) = switch("MCL_LIST_SELECT") {
            // Rows by their place in the list's order, as last shown (a pick names a place).
            let all = st.shown.clone();
            let picked: Vec<usize> = rows(&spec)
                .into_iter()
                .filter(|place| *place < all.len())
                .collect();
            st.sel.apply(Pick::Clear, &all);
            for r in &picked {
                st.sel.apply(Pick::Toggle(*r), &all);
            }
            if let Some(first) = picked.first() {
                st.sel.apply(Pick::Focus(*first), &all);
            }
        }
        st.dev_menu = match switch("MCL_LIST_MENU").as_deref() {
            Some("1") => Some(true),
            Some("2") => Some(false),
            _ => None,
        };
        if let Some(s) = switch("MCL_LIST_SORT").as_deref().and_then(sort) {
            st.sort = Some(s);
        }
        st.dev_header = switch("MCL_LIST_HEADER").as_deref().and_then(header);
        st.dev_tip = switch("MCL_LIST_TIP").as_deref() == Some("1");
        if let Some([x0, y0, x1, y1]) = switch("MCL_LIST_BOX").and_then(|v| points(&v)) {
            // As a press on blank space and a drag: rows counted from the list's first row.
            let (top, row_h) = st.dev_rows;
            st.marquee = Some(Marquee {
                x: x0,
                row: st.scroll as f32 + (y0 - top) / row_h,
                base: Vec::new(),
                ends: Default::default(),
            });
            st.dev_box = Some(egui::pos2(x1, y1));
            super::take_keys(ui, id);
        }
        if st.dev_menu.is_some() || switch("MCL_LIST_KEYS").as_deref() == Some("marks") {
            // As a right-click or a key does: the list has the keys.
            super::take_keys(ui, id);
        }
        ui.ctx().request_repaint();
    }
    st.dev_hover = switch("MCL_LIST_HOVER").and_then(|v| v.parse().ok());
    match switch("MCL_LIST_KEYS").as_deref() {
        Some("marks") => {
            super::show_focus_marks(ui.ctx());
            st.tip_by_keys = true;
        }
        Some("off") => ui.memory_mut(|m| m.surrender_focus(id)),
        _ => {}
    }
}

/// Four numbers as `x0,y0,x1,y1` give them.
fn points(spec: &str) -> Option<[f32; 4]> {
    let v: Vec<f32> = spec
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect();
    v.try_into().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn rows_are_read_as_lists_and_ranges() {
        assert_eq!(super::rows("3,5-7"), [3, 5, 6, 7]);
        assert_eq!(super::rows(" 1 , x, 2-2"), [1, 2]);
        assert!(super::rows("").is_empty());
    }

    #[test]
    fn a_box_is_read_as_four_numbers() {
        assert_eq!(super::points("1, 2,3,4.5"), Some([1.0, 2.0, 3.0, 4.5]));
        assert_eq!(super::points("1,2,3"), None);
    }

    #[test]
    fn sorts_and_header_looks_are_read() {
        use super::Look;
        assert_eq!(super::sort("2"), Some((2, true)));
        assert_eq!(super::sort(" 1 , desc"), Some((1, false)));
        assert_eq!(super::sort("1,sideways"), None);
        assert_eq!(super::header("3,hot"), Some((3, Look::Hot)));
        assert_eq!(super::header("0,pressed"), Some((0, Look::Pressed)));
        assert_eq!(super::header("0"), None);
    }
}
