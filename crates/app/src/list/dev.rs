//! Development switches for a list's states (debug builds and the `dev` feature only, as
//! `MCL_DATA_DIR`), so a test copy shows them in a screenshot without a mouse or keyboard:
//!
//! - `MCL_LIST=<name>`: the list they apply to (`tree`, `results`, `registry`);
//! - `MCL_LIST_SELECT=3,5-7`: those rows selected (by their place in the list's own order), the
//!   first one focused;
//! - `MCL_LIST_HOVER=<row>`: that row drawn as under the pointer;
//! - `MCL_LIST_KEYS=marks`: the list has the keys and shows its focus mark, as after a key;
//!   `off`: another control has the keys (the quieter selection);
//! - `MCL_LIST_MENU=1`: the context menu open on the focused row, the list having the keys.

use egui::{Id, Ui};

use super::{ListState, Pick};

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

