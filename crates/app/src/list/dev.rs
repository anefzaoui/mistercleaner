//! Development switches for a list's states (debug builds and the `dev` feature only, as
//! `MCL_DATA_DIR`), so a test copy shows them in a screenshot without a mouse or keyboard:
//!
//! - `MCL_LIST=<name>`: the list they apply to (`tree`, `results`, `registry`,
//!   `registry-issues`, `tools`);
//! - `MCL_LIST_SELECT=3,5-7`: those rows selected (by their place in the list's own order), the
//!   first one focused;
//! - `MCL_LIST_HOVER=<row>`: that row drawn as under the pointer;
//! - `MCL_LIST_KEYS=marks`: the list has the keys and shows its focus mark, as after a key;
//!   `off`: another control has the keys (the quieter selection);
//! - `MCL_LIST_MENU=1`: the context menu open on the focused row, the list having the keys;
//! - `MCL_LIST_SORT=<column>[,desc]`: sorted by that column (counted from 0), ascending unless
//!   `desc`;
//! - `MCL_LIST_HEADER=<column>,hot|pressed`: that column's header drawn as under the pointer or
//!   held.

use egui::{Id, Ui};

use super::{ListState, Look, Pick};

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
    if !st.dev_done {
        st.dev_done = true;
        if let Some(spec) = switch("MCL_LIST_SELECT") {
            let picked = rows(&spec);
            let all: Vec<usize> = (0..=picked.iter().copied().max().unwrap_or(0)).collect();
            st.sel.apply(Pick::Clear, &all);
            for r in &picked {
                st.sel.apply(Pick::Toggle(*r), &all);
            }
            if let Some(first) = picked.first() {
                st.sel.apply(Pick::Focus(*first), &all);
            }
        }
        st.dev_menu = switch("MCL_LIST_MENU").as_deref() == Some("1");
        if let Some(s) = switch("MCL_LIST_SORT").as_deref().and_then(sort) {
            st.sort = Some(s);
        }
        st.dev_header = switch("MCL_LIST_HEADER").as_deref().and_then(header);
        if st.dev_menu || switch("MCL_LIST_KEYS").as_deref() == Some("marks") {
            // As a right-click or a key does: the list has the keys.
            super::take_keys(ui, id);
        }
        ui.ctx().request_repaint();
    }
    st.dev_hover = switch("MCL_LIST_HOVER").and_then(|v| v.parse().ok());
    match switch("MCL_LIST_KEYS").as_deref() {
        Some("marks") => super::show_focus_marks(ui.ctx()),
        Some("off") => ui.memory_mut(|m| m.surrender_focus(id)),
        _ => {}
    }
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
