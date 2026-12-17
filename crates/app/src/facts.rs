//! One view for every System Info category (#77): it draws any [`Page`] of mcl-sysinfo as
//! foldable sections of label/value rows, chips and tables, in the app's own palette and fonts,
//! and lets people take the facts away: a copy button on each row (on hover), on each section
//! and for the page; a mouse selection across rows and sections; Ctrl+A and Ctrl+C; a context
//! menu (copy the value, the row, the section, the page; select all); hover explanations of
//! technical terms; and a switch that hides identifying details from copies.
//!
//! Text is egui's (the app's Segoe UI at 12 px, as its buttons and headings), so it can be
//! measured to the character for selection, and it stays sharp at every display scale. The
//! selection is our own (mcl-sysinfo's select.rs), over the page's pieces of text in reading
//! order: egui's own label selection can't select a whole page from Ctrl+A or the menu, and
//! copies in its own layout, not ours.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::text::CCursor;
use egui::{
    Align2, Color32, CornerRadius, Event, Galley, Id, Key, Modifiers, Order, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use mcl_sysinfo::copy::{self, Piece};
use mcl_sysinfo::select::{Caret, Selection};
use mcl_sysinfo::{ChipState, Item, Page};

use crate::theme;
use crate::widgets::{self as w, bold, font};

const PAD: f32 = 16.0;
/// The page's title band, above the scrolled sections.
const HEAD_H: f32 = 48.0;
const SB_W: f32 = 10.0;
const CARD_GAP: f32 = 12.0;
const CARD_HEAD: f32 = 30.0;
const ROW_H: f32 = 22.0;
const CHIP_H: f32 = 20.0;
const CHIP_PITCH: f32 = 26.0;
const TEXT_PX: f32 = 12.0;
const TITLE_PX: f32 = 16.0;
/// The room a row keeps on its right for its copy button.
const ROW_BUTTON: f32 = 36.0;

/// What the view keeps between frames.
pub struct View {
    page: String,
    /// How many pieces of text the page had last frame.
    pieces: usize,
    scroll: f32,
    folded: HashSet<(String, usize)>,
    sel: Option<Selection>,
    dragging: bool,
    menu: Option<Menu>,
    /// "Copied" and when it was said (seconds of egui's clock).
    flash: Option<(String, f64)>,
    /// Copies mask identifying details (serial numbers, addresses).
    pub hide_private: bool,
    thumb_grab: Option<f32>,
    demo: Demo,
}

impl Default for View {
    fn default() -> Self {
        View {
            page: String::new(),
            pieces: 0,
            scroll: 0.0,
            folded: HashSet::new(),
            sel: None,
            dragging: false,
            menu: None,
            flash: None,
            hide_private: true,
            thumb_grab: None,
            demo: Demo::from_env(),
        }
    }
}

/// Dev-only states for screenshots (`MCL_FACTS_DEMO=select,menu,hover,hint,copied` and
/// `MCL_FACTS_SCROLL=<points>` in debug builds or with the `dev` feature): a test copy is never
/// given real mouse or keyboard input, so these show what a click, a drag, a hover or the wheel
/// would.
#[derive(Default, Clone)]
struct Demo {
    scroll: Option<f32>,
    select: bool,
    menu: bool,
    hover: bool,
    hint: bool,
    copied: bool,
    applied: HashSet<String>,
}

impl Demo {
    fn from_env() -> Demo {
        if !(cfg!(debug_assertions) || cfg!(feature = "dev")) {
            return Demo::default();
        }
        let v = std::env::var("MCL_FACTS_DEMO").unwrap_or_default();
        let has = |k: &str| v.split(',').any(|p| p.trim() == k);
        Demo {
            scroll: std::env::var("MCL_FACTS_SCROLL")
                .ok()
                .and_then(|s| s.trim().parse().ok()),
            select: has("select"),
            menu: has("menu"),
            hover: has("hover"),
            hint: has("hint"),
            copied: has("copied"),
            applied: HashSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// A row, chip list or table row: the piece under the pointer (if any), its item, and the
    /// table row.
    Item {
        piece: Option<usize>,
        s: usize,
        i: usize,
        row: Option<usize>,
    },
    Section(usize),
    Page,
}

struct Menu {
    pos: Pos2,
    target: Target,
    /// The frame it opened on: that frame's press doesn't close it.
    frame: u64,
}

/// A piece of text placed on the page (content coordinates: from the scrolled area's top-left).
struct Run {
    piece: usize,
    pos: Pos2,
    galley: Arc<Galley>,
}

enum HotKind {
    Header,
    Row {
        i: usize,
        label: Rect,
        hint: Option<String>,
        link: Option<String>,
    },
    Chip {
        i: usize,
        hint: Option<String>,
    },
    TableRow {
        i: usize,
        r: usize,
    },
    Column {
        hint: Option<String>,
    },
}

struct Hot {
    s: usize,
    rect: Rect,
    kind: HotKind,
}

enum Paint {
    Fill(Rect, Color32),
    Border(Rect, Color32),
    Line(Pos2, Pos2, Color32),
    Chip(Rect, ChipState),
    Arrow(Pos2, bool),
    Icon(Rect, String),
    HintMark(Pos2),
}

struct Layout {
    runs: Vec<Run>,
    hots: Vec<Hot>,
    paints: Vec<Paint>,
    /// Each section's card and its header.
    cards: Vec<(usize, Rect, Rect)>,
    height: f32,
}

fn piece_index(page: &Page) -> HashMap<Piece, usize> {
    copy::pieces(page)
        .into_iter()
        .enumerate()
        .map(|(n, (p, _))| (p, n))
        .collect()
}
