//! The list's behaviour, run headless: every interaction a person has with a list (#112), each
//! sent as egui's input events, frame by frame, with no window.

use super::*;
use egui::{Context, PointerButton, RawInput};

/// Rows are 18 px high from y 10; the area is 200 x 190 with a 17 px bar at its right: ten rows
/// in view.
const ROW_H: f32 = 18.0;
const TOP: f32 = 10.0;

fn geo(show: BarShow) -> Geometry {
    Geometry {
        area: Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, TOP + 10.0 * ROW_H)),
        rows: Rect::from_min_max(pos2(0.0, TOP), pos2(200.0, TOP + 10.0 * ROW_H)),
        row_h: ROW_H,
        bar: Some((
            Rect::from_min_max(pos2(183.0, TOP), pos2(200.0, TOP + 10.0 * ROW_H)),
            show,
        )),
    }
}

/// The middle of row `i` (as shown, scrolled to `scroll`), at x.
fn at_row(i: usize, scroll: usize, x: f32) -> Pos2 {
    pos2(x, TOP + (i as f32 - scroll as f32) * ROW_H + ROW_H / 2.0)
}

/// A list of `n` rows, ids `0..n` unless reordered, run frame by frame.
struct Harness {
    ctx: Context,
    st: ListState,
    rows: Vec<usize>,
    levels: Vec<u8>,
    menu: Vec<Command>,
    take_keys: bool,
    bar: BarShow,
    /// The rows painted in the last frame.
    painted: Vec<RowView>,
    time: f64,
    /// A second control after the list, for Tab.
    other: Id,
    /// Frames without the list (its page isn't shown).
    hidden: bool,
}

impl Harness {
    fn new(n: usize) -> Harness {
        Harness {
            ctx: Context::default(),
            st: ListState::default(),
            rows: (0..n).collect(),
            levels: Vec::new(),
            menu: vec![Command::Check, Command::Uncheck, Command::Copy],
            take_keys: false,
            bar: BarShow::WhenNeeded,
            painted: Vec::new(),
            time: 0.0,
            other: Id::unique("other control"),
            hidden: false,
        }
    }

    fn id() -> Id {
        Id::unique("test list")
    }

