//! One view for every System Info category (#77): it draws any [`Page`] of mcl-sysinfo as
//! foldable sections of label/value rows, chips and tables, in the app's own palette and fonts,
//! and lets people take the facts away: a copy button on each row (on hover), on each section
//! and for the page; a mouse selection across rows and sections; Ctrl+A and Ctrl+C; a context
//! menu (copy the value, the row, the section, the page; select all); hover explanations of
//! technical terms; and a switch that hides identifying details from copies. A table sorts by a
//! click on a column's header (#111, facts/sorting.rs); the page is then laid out, selected and
//! copied in the order shown. The page, or one section, is also saved as a text file
//! (facts/save.rs).
//!
//! Text is egui's (the app's Segoe UI at 12 px, as its buttons and headings), so it can be
//! measured to the character for selection, and it stays sharp at every display scale. The
//! selection is our own (mcl-sysinfo's select.rs), over the page's pieces of text in reading
//! order: egui's own label selection can't select a whole page from Ctrl+A or the menu, and
//! copies in its own layout, not ours.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::accesskit::{Live, Role};
use egui::text::CCursor;
use egui::{
    Align2, Color32, CornerRadius, Event, Galley, Id, Key, Modifiers, Order, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use mcl_sysinfo::copy::{self, Piece};
use mcl_sysinfo::order::{Orders, Picked};
use mcl_sysinfo::select::{Caret, Selection};
use mcl_sysinfo::{ChipState, Item, Page};

use crate::list;
use crate::theme;
use crate::widgets::{self as w, bold, font};

mod access;
mod keys;
mod save;
mod sorting;
mod stops;

const PAD: f32 = 16.0;
/// The page's title band, above the scrolled sections.
const HEAD_H: f32 = 48.0;
/// The gap between the title and the page's note beside it.
const NOTE_GAP: f32 = 14.0;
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
/// The room an item's own icon takes before its value: 16 px and a gap.
const ICON_ROOM: f32 = 22.0;
/// A share's bar: its size, and the room it takes after a value.
const BAR_W: f32 = 120.0;
const BAR_H: f32 = 8.0;
const BAR_ROOM: f32 = BAR_W + 16.0;
/// A small graph's height (it is as wide as a bar), and how many values fill it.
const TREND_H: f32 = 16.0;
const TREND_N: usize = 60;
/// What the switch for copies does.
const TOGGLE_HINT: &str = "Copies and saved files show [hidden] in place of serial numbers, addresses and other details that identify this PC. The page itself still shows them.";
/// What a table cell without a fact shows.
const DASH: &str = "\u{2014}";

/// What the view keeps between frames.
pub struct View {
    page: String,
    /// The scrolled page's widget, which has the keyboard focus.
    id: Option<Id>,
    /// How many pieces of text the page had last frame.
    pieces: usize,
    scroll: f32,
    /// Sections folded or opened by the user, against how they start ([`fold_key`]).
    folded: HashSet<(String, String)>,
    /// The selected text; it stays on its rows when a table is sorted another way.
    sel: Option<Picked>,
    sorts: sorting::Sorts,
    dragging: bool,
    menu: Option<Menu>,
    /// Where the keys are, and the words a screen reader has for it while they stay there.
    place: Option<keys::Place>,
    held: Option<access::Held>,
    /// The value a screen reader is asked to say again, when (seconds of egui's clock), and how
    /// many there were.
    again: Option<(String, f64)>,
    repeats: u64,
    /// "Copied" and when it was said (seconds of egui's clock).
    flash: Option<(String, f64)>,
    /// Copies mask identifying details (serial numbers, addresses).
    pub hide_private: bool,
    /// The page, or a section, on its way into a text file.
    saving: save::Saving,
    thumb_grab: Option<f32>,
    demo: Demo,
}

impl Default for View {
    fn default() -> Self {
        View {
            page: String::new(),
            id: None,
            pieces: 0,
            scroll: 0.0,
            folded: HashSet::new(),
            sel: None,
            sorts: sorting::Sorts::default(),
            dragging: false,
            menu: None,
            place: None,
            held: None,
            again: None,
            repeats: 0,
            flash: None,
            hide_private: true,
            saving: save::Saving::default(),
            thumb_grab: None,
            demo: Demo::from_env(),
        }
    }
}

impl View {
    /// Folds section `s` of `page`, or opens it.
    fn turn(&mut self, page: &Page, s: usize) {
        let key = fold_key(page, s);
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
    }

    /// Opens the box that saves `page`, as shown, as a text file.
    fn offer_page(&mut self, page: &Page) {
        let title = format!("Save the page {} as text", page.title);
        self.saving
            .offer(title, mcl_sysinfo::save::File::page(page));
    }

    /// The same for section `s` alone.
    fn offer_section(&mut self, page: &Page, s: usize) {
        let title = format!("Save {} as text", page.sections[s].title);
        self.saving
            .offer(title, mcl_sysinfo::save::File::section(page, s));
    }
}

#[cfg(test)]
impl View {
    /// Whether the keys are on a section's heading.
    fn on_heading(&self) -> bool {
        self.place.is_some_and(|p| p.is_heading())
    }
}

/// Dev-only states for screenshots (`MCL_FACTS_DEMO=select,menu,hover,hint,copied,mask,gap,open,old,keys,save` and
/// `MCL_FACTS_SCROLL=<points>` in debug builds or with the `dev` feature): a test copy is never
/// given real mouse or keyboard input, so these show what a click, a drag, a hover or the wheel
/// would (`keys`: the page has the keys, on its first fact; `save`: the box that saves it is open). `mask` draws every identifying value
/// as a copy with the switch on has it, for shots that are published; `old` shows the page as after
/// three minutes away, its values not read again yet; `storage` gives the Storage
/// page a made-up PC's drives, `bitlocker` one with a volume for each thing its BitLocker row can say
/// (pages/storage_demo.rs).
#[derive(Default, Clone)]
struct Demo {
    scroll: Option<f32>,
    select: bool,
    menu: bool,
    hover: bool,
    hint: bool,
    copied: bool,
    mask: bool,
    /// The values are three minutes old, with new ones on the way.
    old: bool,
    keys: bool,
    save: bool,
    /// Every section open, those that start folded too.
    open: bool,
    /// A table row's first cell without a fact, hovered: its reason shows.
    gap: bool,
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
            mask: has("mask"),
            old: has("old"),
            keys: has("keys"),
            save: has("save"),
            open: has("open"),
            gap: has("gap"),
            applied: HashSet::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    /// A row, chip list or table row: the piece under the pointer (if any), its item, and the
    /// table row, both by their place in the page's own order: the row may move while the menu
    /// is open.
    Item {
        piece: Option<Piece>,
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
    /// The item the keys are on.
    hi: Option<usize>,
}

/// A piece of text placed on the page (content coordinates: from the scrolled area's top-left).
struct Run {
    piece: usize,
    pos: Pos2,
    galley: Arc<Galley>,
    /// The piece's own length in characters when the galley shows a stand-in for it (a dim
    /// dash for a table cell without a fact): a place in the stand-in is the piece's start or
    /// end, and any part of it selected selects it whole.
    whole: Option<usize>,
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
        /// Its cells without a fact, with the reason each gives on hover.
        gaps: Vec<(Rect, String)>,
    },
    /// A table (item `i`), before its rows: its headers' cells, and its first title's piece.
    Table {
        i: usize,
        cells: Vec<Rect>,
        titles: usize,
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
    /// A listed item's own icon, before its value (#87), by its key.
    ItemIcon(Rect, String),
    HintMark(Pos2),
    /// A share of a whole (a disk's used space, memory in use, a load), after a value.
    Bar(Rect, f32),
    /// The last minute's values, after a value: each a share of the highest.
    Trend(Rect, Vec<f32>),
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

/// What a section's folding is remembered by: its own key, which stays with it when sections
/// come and go, else its place on the page.
fn fold_key(page: &Page, s: usize) -> (String, String) {
    let key = page.sections[s].key.clone();
    (page.id.clone(), key.unwrap_or_else(|| format!("#{s}")))
}

/// Lays the page out for a scrolled area `width` wide; `sorted` gives the column a table (its
/// section and item) is sorted by.
fn layout(
    ui: &Ui,
    page: &Page,
    width: f32,
    folded: &dyn Fn(usize) -> bool,
    sorted: &dyn Fn(usize, usize) -> Option<usize>,
) -> Layout {
    let t = theme::get();
    let idx = piece_index(page);
    let p = ui.painter();
    let text = |s: &str, c: Color32| p.layout_no_wrap(s.to_string(), font(TEXT_PX), c);
    let mut l = Layout {
        runs: Vec::new(),
        hots: Vec::new(),
        paints: Vec::new(),
        cards: Vec::new(),
        height: 0.0,
    };
    // One label column for the whole page, wide enough for its longest label.
    let label_w = page
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .filter_map(|it| match it {
            Item::Row(r) => Some((r.label.as_str(), r.hint.is_some())),
            Item::Chips(c) => Some((c.label.as_str(), c.hint.is_some())),
            Item::Table(_) => None,
        })
        .map(|(lab, hint)| text(lab, t.panel_dim).size().x + if hint { 18.0 } else { 0.0 })
        .fold(0.0f32, f32::max);
    let label_w = (label_w + 24.0).clamp(140.0, 300.0).round();
    let (x0, x1) = (PAD, (width - PAD).round());
    let vx = x0 + 16.0 + label_w;
    let mut y = 0.0;
    for (s, sec) in page.sections.iter().enumerate() {
        let top = y;
        let head = Rect::from_min_max(pos2(x0, y), pos2(x1, y + CARD_HEAD));
        l.paints.push(Paint::Fill(head, t.left_bg));
        let open = !folded(s);
        l.paints
            .push(Paint::Arrow(pos2(x0 + 14.0, y + CARD_HEAD / 2.0), open));
        let mut tx = x0 + 26.0;
        let at = Rect::from_min_size(pos2(tx, y + 7.0), vec2(16.0, 16.0));
        let icon = match (&sec.item_icon, &sec.icon) {
            (Some(key), _) => Some(Paint::ItemIcon(at, key.clone())),
            (None, Some(id)) => Some(Paint::Icon(at, id.clone())),
            (None, None) => None,
        };
        if let Some(icon) = icon {
            l.paints.push(icon);
            tx += 22.0;
        }
        let g = p.layout_no_wrap(sec.title.clone(), bold(TEXT_PX), t.text);
        let ty = (y + (CARD_HEAD - g.size().y) / 2.0).round();
        l.runs.push(Run {
            piece: idx[&Piece::Heading(s)],
            pos: pos2(tx, ty),
            galley: g,
            whole: None,
        });
        l.hots.push(Hot {
            s,
            rect: head,
            kind: HotKind::Header,
        });
        y += CARD_HEAD;
        if open {
            l.paints
                .push(Paint::Line(pos2(x0, y - 0.5), pos2(x1, y - 0.5), t.border));
            y += 4.0;
            let first_paint = l.paints.len();
            for (i, item) in sec.items.iter().enumerate() {
                match item {
                    Item::Row(r) => {
                        let lc = if r.link.is_some() {
                            t.group_text
                        } else {
                            t.panel_dim
                        };
                        let lg = text(&r.label, lc);
                        // A missing value's sentence is read too: the labels' grey, 4.5:1 on
                        // a row and a hovered row (theme.rs tests).
                        let vc = if r.missing { t.panel_dim } else { t.panel_text };
                        // A listed item's own icon goes before its value.
                        let ix = if r.icon.is_some() { ICON_ROOM } else { 0.0 };
                        // A share's bar follows its value.
                        let share = r.bar.is_some() || !r.trend.is_empty();
                        let bx = if share { BAR_ROOM } else { 0.0 };
                        let vg = p.layout(
                            r.value.clone(),
                            font(TEXT_PX),
                            vc,
                            (x1 - ROW_BUTTON - vx - ix - bx).max(60.0),
                        );
                        let h = ROW_H.max(vg.size().y + 7.0).max(lg.size().y + 7.0).round();
                        let pad = ((ROW_H - lg.size().y) / 2.0).round();
                        let label = Rect::from_min_size(pos2(x0 + 16.0, y + pad), lg.size());
                        if r.hint.is_some() {
                            l.paints
                                .push(Paint::HintMark(pos2(label.max.x + 10.0, y + ROW_H / 2.0)));
                        }
                        l.runs.push(Run {
                            piece: idx[&Piece::Label(s, i)],
                            pos: label.min,
                            galley: lg,
                            whole: None,
                        });
                        if let Some(key) = &r.icon {
                            l.paints.push(Paint::ItemIcon(
                                Rect::from_min_size(
                                    pos2(vx, (y + (ROW_H - 16.0) / 2.0).round()),
                                    vec2(16.0, 16.0),
                                ),
                                key.clone(),
                            ));
                        }
                        if !r.trend.is_empty() {
                            l.paints.push(Paint::Trend(
                                Rect::from_min_size(
                                    pos2(
                                        (vx + ix + vg.size().x + 12.0).round(),
                                        (y + (ROW_H - TREND_H) / 2.0).round(),
                                    ),
                                    vec2(BAR_W, TREND_H),
                                ),
                                r.trend.clone(),
                            ));
                        }
                        if let Some(share) = r.bar {
                            l.paints.push(Paint::Bar(
                                Rect::from_min_size(
                                    pos2(
                                        (vx + ix + vg.size().x + 12.0).round(),
                                        (y + (ROW_H - BAR_H) / 2.0).round(),
                                    ),
                                    vec2(BAR_W, BAR_H),
                                ),
                                share,
                            ));
                        }
                        l.runs.push(Run {
                            piece: idx[&Piece::Value(s, i)],
                            pos: pos2(vx + ix, y + pad),
                            galley: vg,
                            whole: None,
                        });
                        l.hots.push(Hot {
                            s,
                            rect: Rect::from_min_max(pos2(x0 + 1.0, y), pos2(x1 - 1.0, y + h)),
                            kind: HotKind::Row {
                                i,
                                label: label.expand2(vec2(2.0, 2.0)).union(Rect::from_center_size(
                                    pos2(label.max.x + 8.0, y + ROW_H / 2.0),
                                    vec2(12.0, 12.0),
                                )),
                                hint: r.hint.clone(),
                                link: r.link.clone(),
                            },
                        });
                        y += h;
                    }
                    Item::Chips(c) => {
                        let lg = text(&c.label, t.panel_dim);
                        let pad = ((ROW_H - lg.size().y) / 2.0).round();
                        let label = Rect::from_min_size(pos2(x0 + 16.0, y + pad), lg.size());
                        if c.hint.is_some() {
                            l.paints
                                .push(Paint::HintMark(pos2(label.max.x + 10.0, y + ROW_H / 2.0)));
                        }
                        l.runs.push(Run {
                            piece: idx[&Piece::Label(s, i)],
                            pos: label.min,
                            galley: lg,
                            whole: None,
                        });
                        let (mut cx, mut cy) = (vx, y + 1.0);
                        for (k, chip) in c.chips.iter().enumerate() {
                            let col = if chip.state == ChipState::Off {
                                t.panel_dim
                            } else {
                                t.text
                            };
                            let g = text(&chip.text, col);
                            let cw = (g.size().x + 16.0).round();
                            if cx + cw > x1 - ROW_BUTTON && cx > vx {
                                cx = vx;
                                cy += CHIP_PITCH;
                            }
                            let rect = Rect::from_min_size(pos2(cx, cy), vec2(cw, CHIP_H));
                            l.paints.push(Paint::Chip(rect, chip.state));
                            l.runs.push(Run {
                                piece: idx[&Piece::Chip(s, i, k)],
                                pos: pos2(cx + 8.0, (cy + (CHIP_H - g.size().y) / 2.0).round()),
                                galley: g,
                                whole: None,
                            });
                            l.hots.push(Hot {
                                s,
                                rect,
                                kind: HotKind::Chip {
                                    i,
                                    hint: chip.hint.clone(),
                                },
                            });
                            cx += cw + 6.0;
                        }
                        let h = (cy - y) + CHIP_PITCH;
                        // Under the chips, so a chip's own hover wins.
                        let at = l.hots.len() - c.chips.len();
                        l.hots.insert(
                            at,
                            Hot {
                                s,
                                rect: Rect::from_min_max(pos2(x0 + 1.0, y), pos2(x1 - 1.0, y + h)),
                                kind: HotKind::Row {
                                    i,
                                    label: label.expand2(vec2(2.0, 2.0)).union(
                                        Rect::from_center_size(
                                            pos2(label.max.x + 8.0, y + ROW_H / 2.0),
                                            vec2(12.0, 12.0),
                                        ),
                                    ),
                                    hint: c.hint.clone(),
                                    link: None,
                                },
                            },
                        );
                        y += h;
                    }
                    Item::Table(tb) => {
                        y += 4.0;
                        let tx = x0 + 16.0;
                        let heads: Vec<Arc<Galley>> = tb
                            .columns
                            .iter()
                            .map(|c| text(&c.title, t.panel_dim))
                            .collect();
                        // A cell without a fact shows a dim dash; copies keep its words, and
                        // its reason shows on hover.
                        let gaps: Vec<Vec<Option<String>>> = (0..tb.rows.len())
                            .map(|r| (0..tb.columns.len()).map(|c| tb.missing(r, c)).collect())
                            .collect();
                        let cells: Vec<Vec<Arc<Galley>>> = tb
                            .rows
                            .iter()
                            .zip(&gaps)
                            .map(|(r, gap)| {
                                (0..tb.columns.len())
                                    .map(|c| match gap[c] {
                                        Some(_) => text(DASH, t.panel_dim),
                                        None => {
                                            text(r.get(c).map_or("", String::as_str), t.panel_text)
                                        }
                                    })
                                    .collect()
                            })
                            .collect();
                        // A table that lists items with their own icons (#87) keeps room for
                        // them before its first column's text.
                        let ix = if tb.icons.iter().any(Option::is_some) {
                            ICON_ROOM
                        } else {
                            0.0
                        };
                        let natural: Vec<f32> = (0..tb.columns.len())
                            .map(|c| {
                                let w = cells
                                    .iter()
                                    .map(|r| r[c].size().x)
                                    .fold(heads[c].size().x, f32::max);
                                (w + 20.0 + if c == 0 { ix } else { 0.0 }).round()
                            })
                            .collect();
                        // The card's width, inside the same insets as its rows.
                        let widths = table_widths(&natural, &tb.columns, x1 - 16.0 - tx);
                        let right = (tx + widths.iter().sum::<f32>()).min(x1 - 16.0);
                        let top = y;
                        let hrow = Rect::from_min_max(pos2(tx, y), pos2(right, y + 24.0));
                        l.paints.push(Paint::Fill(hrow, t.left_bg));
                        l.paints.push(Paint::Line(
                            pos2(tx, hrow.max.y - 0.5),
                            pos2(right, hrow.max.y - 0.5),
                            t.border,
                        ));
                        // Each listed item's own icon, before its first cell (rows start under
                        // the 24 px header).
                        for r in 0..tb.rows.len() {
                            if let Some(key) = tb.icon(r) {
                                let top = y + 24.0 + r as f32 * ROW_H;
                                l.paints.push(Paint::ItemIcon(
                                    Rect::from_min_size(
                                        pos2(tx + 10.0, (top + (ROW_H - 16.0) / 2.0).round()),
                                        vec2(16.0, 16.0),
                                    ),
                                    key.to_string(),
                                ));
                            }
                        }
                        let sorted_by = sorted(s, i);
                        // Places a row's text; `whole` gives a stand-in's piece its own length.
                        let mut place = |row: usize,
                                         gs: &[Arc<Galley>],
                                         whole: &dyn Fn(usize) -> Option<usize>,
                                         top: f32,
                                         h: f32| {
                            let mut cx = tx;
                            for (c, g) in gs.iter().enumerate() {
                                let gx = if tb.columns[c].right {
                                    cx + widths[c] - 10.0 - g.size().x
                                } else if c == 0 {
                                    cx + 10.0 + ix
                                } else {
                                    cx + 10.0
                                };
                                // The sorted title leaves room for its chevron.
                                let gx = if row == 0 && sorted_by == Some(c) {
                                    let end = (cx + widths[c]).min(right);
                                    gx.min(end - list::CHEVRON_ROOM - g.size().x)
                                } else {
                                    gx
                                };
                                l.runs.push(Run {
                                    piece: idx[&Piece::Cell(s, i, row, c)],
                                    pos: pos2(gx.round(), (top + (h - g.size().y) / 2.0).round()),
                                    galley: g.clone(),
                                    whole: whole(c),
                                });
                                cx += widths[c];
                            }
                        };
                        place(0, &heads, &|_| None, y, 24.0);
                        let mut cx = tx;
                        let heads_at = widths.iter().map(|w| {
                            // A table wider than its card ends at its frame.
                            let end = (cx + w).min(right);
                            let cell =
                                Rect::from_min_max(pos2(cx.min(right), y), pos2(end, y + 24.0));
                            cx += w;
                            cell
                        });
                        l.hots.push(Hot {
                            s,
                            kind: HotKind::Table {
                                i,
                                cells: heads_at.collect(),
                                titles: idx[&Piece::Cell(s, i, 0, 0)],
                            },
                            rect: Rect::from_min_max(
                                hrow.min,
                                pos2(right, hrow.max.y + tb.rows.len() as f32 * ROW_H),
                            ),
                        });
                        y += 24.0;
                        for (r, gs) in cells.iter().enumerate() {
                            let row = &tb.rows[r];
                            let gap = &gaps[r];
                            let whole = |c: usize| {
                                gap[c]
                                    .as_ref()
                                    .map(|_| row.get(c).map_or(0, |x| x.chars().count()))
                            };
                            place(r + 1, gs, &whole, y, ROW_H);
                            if r > 0 {
                                l.paints.push(Paint::Line(
                                    pos2(tx + 1.0, y - 0.5),
                                    pos2(right - 1.0, y - 0.5),
                                    t.table_rule,
                                ));
                            }
                            let mut cx = tx;
                            let mut holes = Vec::new();
                            for (c, why) in gap.iter().enumerate() {
                                if let Some(why) = why {
                                    holes.push((
                                        Rect::from_min_size(pos2(cx, y), vec2(widths[c], ROW_H)),
                                        why.clone(),
                                    ));
                                }
                                cx += widths[c];
                            }
                            l.hots.push(Hot {
                                s,
                                rect: Rect::from_min_max(pos2(tx, y), pos2(right, y + ROW_H)),
                                kind: HotKind::TableRow {
                                    i,
                                    r: r + 1,
                                    gaps: holes,
                                },
                            });
                            y += ROW_H;
                        }
                        // The table's frame, over its header band and rows.
                        l.paints.push(Paint::Border(
                            Rect::from_min_max(pos2(tx, top), pos2(right, y)),
                            t.border,
                        ));
                        y += 4.0;
                    }
                }
            }
            // A section's bars start at one x, after its longest value, room allowing.
            let bars = first_paint..l.paints.len();
            let start = l.paints[bars.clone()]
                .iter()
                .filter_map(|p| match p {
                    Paint::Bar(rc, _) | Paint::Trend(rc, _) => Some(rc.min.x),
                    _ => None,
                })
                .fold(f32::MIN, f32::max);
            for p in &mut l.paints[bars] {
                if let Paint::Bar(rc, _) | Paint::Trend(rc, _) = p
                    && start + BAR_W <= x1 - ROW_BUTTON
                {
                    *rc = Rect::from_min_size(pos2(start, rc.min.y), rc.size());
                }
            }
            y += 6.0;
        }
        let card = Rect::from_min_max(pos2(x0, top), pos2(x1, y));
        l.paints.push(Paint::Border(card, t.border));
        l.cards.push((s, card, head));
        y += CARD_GAP;
    }
    l.height = y;
    l
}

/// A table's column widths: each column's own (`natural`), with the room left over in `avail`
/// given to the column marked to fill, else to the widest text column (else the widest). A
/// table wider than `avail` keeps its own widths.
fn table_widths(natural: &[f32], columns: &[mcl_sysinfo::Column], avail: f32) -> Vec<f32> {
    let mut w = natural.to_vec();
    let total: f32 = w.iter().sum();
    // The first of equally wide columns.
    let widest = |text_only: bool| {
        (0..w.len())
            .filter(|&c| !text_only || !columns.get(c).is_some_and(|k| k.right))
            .max_by(|&a, &b| w[a].total_cmp(&w[b]).then(b.cmp(&a)))
    };
    let fill = columns
        .iter()
        .position(|c| c.fill)
        .filter(|&c| c < w.len())
        .or_else(|| widest(true))
        .or_else(|| widest(false));
    if let Some(f) = fill
        && total < avail
    {
        w[f] += (avail - total).floor();
    }
    w
}

/// A place in a run's galley as a place in its piece: in a stand-in, its start or its end.
fn piece_place(galley_index: usize, whole: Option<usize>) -> usize {
    match whole {
        Some(n) if galley_index > 0 => n,
        Some(_) => 0,
        None => galley_index,
    }
}

/// The characters `range` covers in `galley`, as rectangles (one per row it spans).
fn range_rects(galley: &Galley, range: std::ops::Range<usize>) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut start = 0;
    for row in &galley.rows {
        let n = row.char_count_including_newline().0;
        let (a, b) = (range.start.max(start), range.end.min(start + n));
        if a < b {
            let x0 = if a == start {
                row.rect().min.x
            } else {
                galley.pos_from_cursor(CCursor::new(a)).min.x
            };
            let x1 = if b == start + n {
                row.rect().max.x
            } else {
                galley.pos_from_cursor(CCursor::new(b)).min.x
            };
            out.push(Rect::from_min_max(
                pos2(x0, row.rect().min.y),
                pos2(x1, row.rect().max.y),
            ));
        }
        start += n;
    }
    out
}

/// The place in the text nearest to `p` (content coordinates).
fn hit(l: &Layout, p: Pos2) -> Option<Caret> {
    let key = |r: &Run| {
        let rect = Rect::from_min_size(r.pos, r.galley.size());
        let dy = if p.y < rect.min.y - 3.0 {
            rect.min.y - p.y
        } else if p.y > rect.max.y + 3.0 {
            p.y - rect.max.y
        } else {
            0.0
        };
        let dx = if p.x < rect.min.x {
            rect.min.x - p.x
        } else if p.x > rect.max.x {
            p.x - rect.max.x
        } else {
            0.0
        };
        (dy, dx)
    };
    let run = l.runs.iter().min_by(|a, b| {
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    })?;
    let c = run.galley.cursor_from_pos(p - run.pos);
    Some(Caret::new(run.piece, piece_place(c.index.0, run.whole)))
}

/// What the page asks of its caller.
pub enum Asked {
    /// A Summary line was clicked: open this category.
    Open(String),
}

fn snap(r: Rect) -> Rect {
    Rect::from_min_max(r.min.round(), r.max.round())
}

/// Draws `page` over `r` and handles its input. `icon` gives a category's 16 px icon by id;
/// `item_icon` what the shared icon layer (appicons.rs) needs to find a listed item's own icon,
/// by the item's key.
pub fn show(
    ui: &mut Ui,
    r: Rect,
    page: &Page,
    v: &mut View,
    icon: &dyn Fn(&str) -> Option<&'static crate::icons::Icon>,
    item_icon: &dyn Fn(&str) -> Option<crate::appicons::Known>,
) -> Option<Asked> {
    let t = theme::get();
    // The tables' rows as their headers sort them: from here on the page is the one shown.
    let orders = v.sorts.orders(page);
    let sorted;
    let page = if orders.is_empty() {
        page
    } else {
        sorted = orders.shown(page);
        &sorted
    };
    let masked;
    let page = if v.demo.mask {
        masked = copy::masked(page);
        &masked
    } else {
        page
    };
    let older;
    let page = if v.demo.old {
        older = page
            .clone()
            .from_before(std::time::Duration::from_secs(180));
        &older
    } else {
        page
    };
    let ctx = ui.ctx().clone();
    let now = ui.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let pieces = copy::pieces(page);
    // Another page, or this one grown (the CPU read arrived): a selection's places no longer
    // point at the same text.
    let other_page = v.page != page.id;
    if other_page || v.pieces != pieces.len() {
        if other_page {
            v.scroll = 0.0;
        }
        v.page = page.id.clone();
        v.pieces = pieces.len();
        v.sel = None;
        v.menu = None;
        v.dragging = false;
    }
    if other_page {
        v.place = None;
        v.held = None;
        v.again = None;
    }
    w::fill_px(ui, r, t.content_bg);
    let mut asked = None;
    let copy_to = |text: String, what: &str, v: &mut View| {
        ctx.copy_text(text);
        v.flash = Some((format!("Copied {what}"), now));
    };

    // ---- The title band: title, the identifying-details switch, Copy page ----
    let title = w::text(
        ui,
        r.min + vec2(PAD, 14.0),
        &page.title,
        bold(TITLE_PX),
        t.text,
    );
    let save_page =
        Rect::from_min_size(pos2(r.max.x - PAD - 62.0, r.min.y + 12.0), vec2(62.0, 24.0));
    let copy_page = Rect::from_min_size(save_page.min - vec2(96.0, 0.0), vec2(90.0, 24.0));
    // Focus marks show only for someone using the keys.
    let keys_used = list::keyboard_in_use(&ctx);
    let button = w::button(ui, copy_page, "Copy page", false, true);
    if button.has_focus() && keys_used {
        list::focus_mark(ui, copy_page.shrink(3.0), t.text);
    }
    if button.clicked() {
        let text = copy::page_text(page, v.hide_private);
        copy_to(text, "the page", v);
    }
    let button = w::button(ui, save_page, "Save...", false, true);
    if button.has_focus() && keys_used {
        list::focus_mark(ui, save_page.shrink(3.0), t.text);
    }
    let save_key = v.menu.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
    let save_shown = v.demo.save && v.demo.applied.insert(format!("save:{}", page.id));
    if button.clicked() || save_key || save_shown {
        v.offer_page(page);
    }
    let toggle_text = "Hide identifying details in copies";
    let tg = ui
        .painter()
        .layout_no_wrap(toggle_text.into(), font(TEXT_PX), t.text);
    let tx = copy_page.min.x - 16.0 - tg.size().x;
    // "Copied..." has the place for its moment.
    if let Some(note) = page.note.as_ref().filter(|_| v.flash.is_none()) {
        let left = title.max.x + NOTE_GAP;
        // The switch starts 20 before its words.
        let room = tx - 20.0 - NOTE_GAP - 6.0 - left;
        let whole = |s: &str| {
            ui.painter()
                .layout_no_wrap(s.to_string(), font(TEXT_PX), t.panel_dim)
        };
        // Without room for all of it, the age alone, then only how long ago, and in the end as
        // much of that as fits: never into the switch.
        let age = note.split_once(". ").map_or(note.as_str(), |(age, _)| age);
        let ago = age.strip_prefix("Values from ").unwrap_or(age);
        let mut g = whole(note);
        for shorter in [age, ago] {
            if g.size().x > room {
                g = whole(shorter);
            }
        }
        if g.size().x > room {
            let mut job =
                egui::text::LayoutJob::simple_singleline(ago.into(), font(TEXT_PX), t.panel_dim);
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
            g = ui.painter().layout_job(job);
        }
        let y = (r.min.y + 24.0 - g.size().y / 2.0).round();
        let at = Rect::from_min_size(pos2(left, y), g.size());
        // Read with the page, not announced: nobody asked for it.
        let said = ui.interact(at, ui.scope_id().with("facts-note"), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, note));
        ui.painter().galley(at.min, g, t.panel_dim);
    }
    let boxr = Rect::from_min_size(pos2(tx - 18.0, r.min.y + 18.0), vec2(12.0, 12.0));
    let toggle = Rect::from_min_max(
        boxr.min - vec2(2.0, 4.0),
        pos2(copy_page.min.x - 12.0, boxr.max.y + 4.0),
    );
    let tr = ui.interact(toggle, ui.scope_id().with("facts-hide"), Sense::click());
    if tr.clicked() {
        v.hide_private = !v.hide_private;
    }
    w::fill_px(ui, boxr, t.box_border);
    w::fill_px(ui, boxr.shrink(1.0), t.box_fill);
    if v.hide_private {
        tick(ui, boxr, t.tick);
    }
    ui.painter().galley(
        pos2(tx, (boxr.center().y - tg.size().y / 2.0).round()),
        tg,
        t.text,
    );
    if tr.hovered() {
        tooltip(ui, tr.rect.left_bottom() + vec2(0.0, 4.0), TOGGLE_HINT);
    }
    tr.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, v.hide_private, toggle_text));
    ctx.accesskit_node_builder(tr.id, |b| b.set_description(TOGGLE_HINT));
    if tr.has_focus() && keys_used {
        list::focus_mark(ui, toggle, t.text);
    }
    if v.demo.copied && v.demo.applied.insert(format!("copied:{}", page.id)) {
        v.flash = Some(("Copied the page".into(), now));
    }
    if let Some((msg, at)) = &v.flash {
        let left = now - at;
        if left < 1.6 || v.demo.copied {
            let g = ui
                .painter()
                .layout_no_wrap(msg.clone(), font(TEXT_PX), t.panel_dim);
            let x = boxr.min.x - 20.0 - g.size().x;
            // A screen reader says it, once: the user copied something.
            let said = Rect::from_min_size(pos2(x, boxr.min.y), g.size());
            let said = ui.interact(said, ui.scope_id().with("facts-flash"), Sense::hover());
            said.widget_info(|| WidgetInfo::labeled(Role::Label, true, msg));
            ctx.accesskit_node_builder(said.id, |b| b.set_live(Live::Polite));
            ui.painter().galley(
                pos2(x, (boxr.center().y - g.size().y / 2.0).round()),
                g,
                t.panel_dim,
            );
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        } else if !v.demo.copied {
            v.flash = None;
        }
    }

    // ---- The scrolled sections ----
    let view = Rect::from_min_max(
        pos2(r.min.x, r.min.y + HEAD_H),
        pos2(r.max.x - SB_W, r.max.y),
    );
    // Turned from how it starts by the user.
    let folded_now: HashSet<usize> = (0..page.sections.len())
        .filter(|&s| {
            let closed = page.sections[s].closed && !v.demo.open;
            v.folded.contains(&fold_key(page, s)) != closed
        })
        .collect();
    let l = layout(
        ui,
        page,
        view.width(),
        &|s| folded_now.contains(&s),
        &|s, i| v.sorts.column(s, i),
    );
    let max_scroll = (l.height - view.height()).max(0.0);
    if let Some(at) = v.demo.scroll
        && v.demo
            .applied
            // Again whenever the page grows (live values arrive after the first frame).
            .insert(format!("scroll:{}:{}", page.id, l.height.round()))
    {
        v.scroll = at;
    }
    v.scroll = v.scroll.clamp(0.0, max_scroll);
    let origin = |v: &View| pos2(view.min.x, view.min.y - v.scroll.round());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let over_view =
        pointer.is_some_and(|p| view.contains(p)) && v.menu.is_none() && !v.saving.busy();

    // Wheel.
    if over_view {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 {
            v.scroll = (v.scroll - wheel).clamp(0.0, max_scroll);
        }
    }

    // The keys, and what a screen reader asks for.
    let view_id = ui.scope_id().with("facts-view");
    let mut demo_down = false;
    v.id = Some(view_id);
    let reader = access::on(ui);
    // A press on the page gives it the keys, at the line pressed.
    let press = ui
        .input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()))
        .flatten()
        .filter(|p| view.contains(*p) && v.menu.is_none())
        .filter(|p| ctx.layer_id_at(*p).is_none_or(|l| l == ui.layer_id()));
    if press.is_some() {
        list::take_keys(ui, view_id);
    }
    // Again when the page's facts arrive.
    let keys_on = format!("keys:{}:{}", page.id, pieces.len());
    if v.demo.keys && v.demo.applied.insert(keys_on) {
        v.place = None;
        list::take_keys(ui, view_id);
        list::show_focus_marks(&ctx);
        demo_down = true;
    }
    let is_open = |s: usize| !folded_now.contains(&s);
    let base = ui.scope_id().with(page.id.as_str());
    let mut stops = Vec::new();
    let mut act = None;
    if reader || ui.memory(|m| m.has_focus(view_id)) {
        stops = stops::stops(base, page, &l, &orders);
        let asks = if reader {
            access::asks(ui, &stops, &is_open)
        } else {
            access::Asks::default()
        };
        if let Some(at) = asks.show {
            v.scroll = keys::scrolled_to(v.scroll, view.height(), at);
        }
        if asks.go.is_some() {
            v.place = asks.go;
            list::take_keys(ui, view_id);
        }
        act = asks.act;
        if ui.memory(|m| m.has_focus(view_id)) && !stops.is_empty() {
            // The arrows and Escape are the page's while it has the keys; Tab moves on.
            list::keep_keys(ui, view_id);
            if let Some(p) = press {
                let p = p - origin(v).to_vec2();
                if let Some(n) = stops.iter().position(|s| s.rect.contains(p)) {
                    v.place = Some(keys::Place::new(&stops, n, None));
                }
            }
            let first = || {
                let shown = |s: &stops::Stop| s.rect.min.y >= v.scroll.round() - 1.0;
                let n = stops.iter().position(shown).unwrap_or(0);
                let n = (n + usize::from(demo_down)).min(stops.len() - 1);
                Some(keys::Place::new(&stops, n, None))
            };
            let place = v.place.and_then(|p| p.find(&stops)).or_else(first);
            v.place = place;
            // An open menu has the keys.
            if let Some(place) = place.filter(|_| v.menu.is_none()) {
                let (to, asked) = keys::pressed(ui, &stops, place, view.height(), &is_open);
                if let Some(to) = to {
                    v.place = Some(to);
                    let at = stops[to.index()].place(to.part);
                    v.scroll = keys::scrolled_to(v.scroll, view.height(), at);
                }
                act = asked.or(act);
            }
        }
        v.scroll = v.scroll.clamp(0.0, max_scroll);
    }
    let has_keys = ui.memory(|m| m.has_focus(view_id)) && !stops.is_empty();
    if reader {
        v.held = v.place.filter(|_| has_keys).map(|place| {
            let again = act == Some(keys::Do::Say);
            let before = v.held.take();
            let held = access::hold(before.clone(), page, &stops, &place, again, v.hide_private);
            if again && before.as_ref() == Some(&held) {
                v.again = Some((held.name().to_string(), now));
                v.repeats += 1;
            }
            held
        });
        v.again = v.again.take().filter(|(_, t)| now - t < access::AGAIN);
    }
    let o = origin(v);
    let to_screen = |p: Pos2| p + o.to_vec2();
    let to_screen_rect = |r: Rect| r.translate(o.to_vec2());

    // Selection by dragging anywhere in the sections (buttons and links take clicks only).
    let had_keys = ui.memory(|m| m.has_focus(view_id));
    let vp = ui.interact(view, view_id, Sense::click_and_drag());
    // A click on one of its lines, or on its menu, is a click on the page: it keeps the keys
    // (egui takes them from a widget when another one, the line, is clicked).
    let inside = |p: Pos2| view.contains(p) || v.menu.is_some();
    let clicked_at = ui.input(|i| {
        let click = i.pointer.any_pressed() || i.pointer.any_click();
        i.pointer.interact_pos().filter(|_| click)
    });
    if had_keys && !vp.has_focus() && clicked_at.is_some_and(inside) {
        list::take_keys(ui, view_id);
    }
    if reader {
        let tree = access::Tree {
            view: view_id,
            page,
            stops: &stops,
            area: view,
            scroll: v.scroll,
            copies_hide: v.hide_private,
            held: v.held.as_ref(),
        };
        access::expose(ui, &tree, &is_open);
        if let (Some((name, _)), Some(place)) = (&v.again, v.place.filter(|_| has_keys)) {
            let at = to_screen_rect(stops[place.index()].place(place.part));
            access::announce(ui, (view_id.with(("again", v.repeats)), view_id), name, at);
            ctx.request_repaint_after_secs(access::AGAIN as f32);
        }
    }
    let content = |p: Pos2| p - o.to_vec2();
    if vp.drag_started_by(egui::PointerButton::Primary)
        && let Some(start) = ui.input(|i| i.pointer.press_origin())
    {
        let shift = ui.input(|i| i.modifiers.shift);
        if let Some(c) = hit(&l, content(start)) {
            v.sel = Some(match v.sel.take() {
                Some(s) if shift => extended(&s, page, &orders, c),
                _ => Picked::new(Selection::at(c), &orders),
            });
            v.dragging = true;
        }
    }
    if v.dragging {
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            if let (Some(sel), Some(c)) = (v.sel.as_mut(), hit(&l, content(p))) {
                *sel = extended(sel, page, &orders, c);
            }
            // Past the top or bottom: scroll along.
            let step = if p.y < view.min.y {
                -(view.min.y - p.y).min(40.0) / 2.0
            } else if p.y > view.max.y {
                (p.y - view.max.y).min(40.0) / 2.0
            } else {
                0.0
            };
            if step != 0.0 {
                v.scroll = (v.scroll + step).clamp(0.0, max_scroll);
                ctx.request_repaint();
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            v.dragging = false;
        }
    }
    // A click anywhere in the sections (on a row too, which takes the click) lets go of the
    // selection, or with Shift extends it; a double click selects the piece under it. Not on a
    // table's headers: those sort, and the selection stays on its rows.
    let (clicked, double) = ui.input(|i| {
        (
            i.pointer.button_clicked(egui::PointerButton::Primary),
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary),
        )
    });
    let on_header = pointer.is_some_and(|p| {
        l.hots.iter().any(|h| match &h.kind {
            HotKind::Table { cells, .. } => cells.iter().any(|c| c.contains(content(p))),
            _ => false,
        })
    });
    if (clicked || double) && over_view && !v.dragging && !on_header {
        let shift = ui.input(|i| i.modifiers.shift);
        let at = pointer.and_then(|p| hit(&l, content(p)));
        v.sel = match (v.sel.take(), at) {
            (_, Some(c)) if double => {
                let len = pieces[c.piece].1.chars().count();
                let whole = Selection {
                    anchor: Caret::new(c.piece, 0),
                    focus: Caret::new(c.piece, len),
                };
                Some(Picked::new(whole, &orders))
            }
            (Some(s), Some(c)) if shift => Some(extended(&s, page, &orders, c)),
            _ => None,
        };
    }

    // Keys: Ctrl+A selects the page, Ctrl+C copies the selection, Escape lets go.
    let texts: Vec<&str> = pieces.iter().map(|(_, s)| s.as_str()).collect();
    // Not while the box that saves is open: they are its own then.
    let behind = v.saving.busy();
    if !behind && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
        v.sel = Some(Picked::new(Selection::all(&texts), &orders));
    }
    if !behind
        && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)))
        && let Some(picked) = &v.sel
        && !picked.sel.is_empty()
    {
        let text = picked.text(page, &orders, v.hide_private);
        copy_to(text, "the selection", v);
        act = None;
    }
    // What the keys or a screen reader asked for.
    match act {
        Some(keys::Do::Fold(s)) => {
            v.turn(page, s);
            ctx.request_repaint();
        }
        Some(keys::Do::Open(s, i)) => {
            if let Item::Row(r) = &page.sections[s].items[i] {
                asked = r.link.clone().map(Asked::Open);
            }
        }
        Some(keys::Do::Sort(s, i, c)) => {
            if let Item::Table(tb) = &page.sections[s].items[i] {
                v.sorts.turn((s, i), tb, c);
                ctx.request_repaint();
            }
        }
        Some(keys::Do::Copy(n, part)) => {
            let (text, what) = stop_text(page, &stops[n], part, v.hide_private);
            copy_to(text, what, v);
        }
        Some(keys::Do::Menu(n, part)) => {
            let stop = &stops[n];
            let at = stop.place(part);
            v.menu = Some(Menu {
                pos: to_screen(at.left_bottom()) + vec2(20.0, 0.0),
                target: match stop.at {
                    stops::At::Head => Target::Section(stop.s),
                    stops::At::Fact { i } => Target::Item {
                        piece: stop_piece(stop, part),
                        s: stop.s,
                        i,
                        row: None,
                    },
                    stops::At::Row { i, r } => Target::Item {
                        piece: stop_piece(stop, part).map(|p| orders.own(p)),
                        s: stop.s,
                        i,
                        row: Some(orders.own_row(stop.s, i, r)),
                    },
                },
                frame,
                hi: Some(0),
            });
        }
        Some(keys::Do::Say) | None => {}
    }
    // Tab goes on to what is after the page: its menu doesn't stay behind.
    if ui.input(|i| i.key_pressed(Key::Tab)) {
        v.menu = None;
    }
    if !behind && ui.input(|i| i.key_pressed(Key::Escape)) {
        if v.menu.is_some() {
            v.menu = None;
        } else {
            v.sel = None;
        }
    }

    // The hot areas: hover, the copy buttons, folding, links, hints, the context menu.
    let mut hovered_row: Option<(usize, Rect)> = None;
    let mut row_button: Option<(Rect, bool)> = None;
    let mut hint_shown: Option<(Pos2, String)> = None;
    let demo_hover = if v.demo.hover || v.demo.hint {
        l.hots
            .iter()
            .position(|h| matches!(&h.kind, HotKind::Row { hint: Some(_), .. }))
    } else if v.demo.gap {
        // The first table row with a cell without a fact, in view.
        l.hots.iter().position(|h| {
            matches!(&h.kind, HotKind::TableRow { gaps, .. } if !gaps.is_empty())
                && view.contains(to_screen(h.rect.center()))
        })
    } else {
        None
    };
    let mut context: Option<Target> = None;
    // The piece under the pointer, as the page's own (a menu's target).
    let under = || {
        let n = pointer.and_then(|p| piece_at(&l, content(p)))?;
        Some(orders.own(pieces[n].0))
    };
    // Each table in view: the Ui its headers and rows are in, and its headers.
    let mut tables: Vec<(Ui, Vec<list::Cell>)> = Vec::new();
    // The titles on a lit or sorted header, by their pieces.
    let mut lit: HashSet<usize> = HashSet::new();
    // They take the mouse only: the keys have their own stops (facts/stops.rs).
    let mouse = Sense::CLICK;
    for (n, h) in l.hots.iter().enumerate() {
        let rect = Rect::from_min_max(to_screen(h.rect.min), to_screen(h.rect.max));
        // A table's headers are there for a screen reader wherever the table is.
        let header = reader && matches!(h.kind, HotKind::Table { .. });
        if !rect.intersects(view) && !header {
            continue;
        }
        let table = |i: usize| match &page.sections[h.s].items[i] {
            Item::Table(t) => Some(t),
            _ => None,
        };
        if let HotKind::Table { i, cells, titles } = &h.kind {
            let Some(tb) = table(*i) else { continue };
            let id = stops::item_ids(base, page, h.s)[*i];
            let mut inside = sorting::table_ui(ui, id, rect);
            inside.set_clip_rect(view.intersect(ui.clip_rect()));
            let at: Vec<Rect> = cells.iter().map(|c| c.translate(o.to_vec2())).collect();
            let cells = v.sorts.headers(&mut inside, id, (h.s, *i), tb, &at);
            for (c, cell) in cells.iter().enumerate() {
                if cell.lit() {
                    lit.insert(titles + c);
                }
                if cell.look != list::Look::Rest
                    && let Some(hint) = &tb.columns[c].hint
                {
                    hint_shown = Some((cell.rect.left_bottom() + vec2(0.0, 4.0), hint.clone()));
                }
                // The headings are the table's first row: its menu copies them, or the table.
                if cell.menu {
                    context = Some(Target::Item {
                        piece: under(),
                        s: h.s,
                        i: *i,
                        row: Some(0),
                    });
                }
            }
            tables.push((inside, cells));
            continue;
        }
        // A table's row is known by its place in the table's own order, inside its table.
        let (host, id) = match &h.kind {
            HotKind::TableRow { i, r, .. } => (
                tables.last().map_or(&*ui, |(inside, _)| inside),
                ui.scope_id()
                    .with(("facts-row", h.s, *i, orders.own_row(h.s, *i, *r))),
            ),
            _ => (&*ui, ui.scope_id().with(("facts-hot", n))),
        };
        let resp = host.interact(rect.intersect(view), id, mouse);
        let forced = demo_hover == Some(n);
        let hovered = (resp.hovered() && !v.dragging) || forced;
        match &h.kind {
            HotKind::Header => {
                if resp.clicked() {
                    v.turn(page, h.s);
                }
                if resp.secondary_clicked() {
                    context = Some(Target::Section(h.s));
                }
                // The section's copy button, always shown (when the header is in view).
                let b = Rect::from_min_size(
                    pos2(rect.max.x - 70.0, rect.min.y + 5.0),
                    vec2(62.0, 20.0),
                );
                if view.contains_rect(b) {
                    let br = ui.interact(b, id.with("copy"), mouse);
                    copy_button(ui, b, Some("Copy"), br.hovered());
                    if br.clicked() {
                        let text = copy::section_text(page, h.s, v.hide_private);
                        copy_to(text, "the section", v);
                    }
                }
                let b = b.translate(vec2(-66.0, 0.0));
                if view.contains_rect(b) {
                    let br = ui.interact(b, id.with("save"), mouse);
                    save::button(ui, b, br.hovered());
                    if br.clicked() {
                        v.offer_section(page, h.s);
                    }
                }
            }
            HotKind::Row {
                i,
                label,
                hint,
                link,
            } => {
                if hovered {
                    hovered_row = Some((n, rect.intersect(view)));
                    let b = Rect::from_min_size(
                        pos2(rect.max.x - 28.0, rect.min.y + 2.0),
                        vec2(20.0, 18.0),
                    );
                    if view.contains_rect(b) {
                        let br = ui.interact(b, id.with("copy"), mouse);
                        if br.clicked() {
                            let text = copy::item_text(page, h.s, *i, v.hide_private);
                            copy_to(text, "the line", v);
                        }
                        // Drawn after the row's background and text (below).
                        row_button = Some((b, br.hovered() || (forced && v.demo.hover)));
                    }
                }
                let lab = Rect::from_min_max(to_screen(label.min), to_screen(label.max));
                let lr = ui.interact(lab, id.with("label"), mouse);
                if let Some(link) = link {
                    if lr.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if lr.clicked() {
                        asked = Some(Asked::Open(link.clone()));
                    }
                }
                if let Some(hint) = hint
                    && (lr.hovered() || (forced && v.demo.hint))
                {
                    hint_shown = Some((lab.left_bottom() + vec2(0.0, 6.0), hint.clone()));
                }
                if resp.secondary_clicked() || lr.secondary_clicked() {
                    context = Some(Target::Item {
                        piece: under(),
                        s: h.s,
                        i: *i,
                        row: None,
                    });
                }
            }
            HotKind::Chip { i, hint } => {
                if let Some(hint) = hint
                    && resp.hovered()
                {
                    hint_shown = Some((rect.left_bottom() + vec2(0.0, 6.0), hint.clone()));
                }
                if resp.secondary_clicked() {
                    context = Some(Target::Item {
                        piece: under(),
                        s: h.s,
                        i: *i,
                        row: None,
                    });
                }
            }
            HotKind::TableRow { i, r, gaps } => {
                if hovered {
                    hovered_row = Some((n, rect.intersect(view)));
                    // A cell without a fact says why.
                    let at = pointer.map(content);
                    if let Some((g, why)) = gaps
                        .iter()
                        .find(|(g, _)| forced || at.is_some_and(|p| g.contains(p)))
                    {
                        hint_shown =
                            Some((to_screen(g.left_bottom()) + vec2(0.0, 4.0), why.clone()));
                    }
                }
                if resp.secondary_clicked() {
                    context = Some(Target::Item {
                        piece: under(),
                        s: h.s,
                        i: *i,
                        row: Some(orders.own_row(h.s, *i, *r)),
                    });
                }
            }
            // Handled above, before its rows.
            HotKind::Table { .. } => {}
        }
    }
    if vp.secondary_clicked() && context.is_none() {
        context = Some(Target::Page);
    }
    if let (Some(target), Some(p)) = (context, pointer) {
        v.menu = Some(Menu {
            pos: p,
            target,
            frame,
            hi: None,
        });
    }

    // Demo states (dev builds): a selection from the first row with an explanation (else the
    // first row), then a menu on it.
    if (v.demo.select || v.demo.menu)
        && v.demo
            .applied
            .insert(format!("sel:{}:{}", page.id, pieces.len()))
    {
        // From the middle of the first row with a hint's label to the middle of the value
        // three rows on.
        let row = |h: &Hot| matches!(h.kind, HotKind::Row { .. });
        if let Some(n) = l
            .hots
            .iter()
            .position(|h| matches!(h.kind, HotKind::Row { hint: Some(_), .. }))
            .or_else(|| l.hots.iter().position(row))
            && let HotKind::Row { i, .. } = l.hots[n].kind
        {
            let s = l.hots[n].s;
            let start = piece_index(page)[&Piece::Label(s, i)];
            let end = (start + 7).min(pieces.len() - 1);
            let part = Selection {
                anchor: Caret::new(start, 2),
                focus: Caret::new(end, pieces[end].1.chars().count() / 2),
            };
            v.sel = Some(Picked::new(part, &orders));
            if v.demo.menu
                && let Some(h) = l.hots.get(n + 2)
                && let HotKind::Row { i: mi, .. } = h.kind
            {
                v.menu = Some(Menu {
                    pos: to_screen(h.rect.center()),
                    target: Target::Item {
                        piece: None,
                        s: h.s,
                        i: mi,
                        row: None,
                    },
                    frame,
                    hi: None,
                });
            }
        }
    }

    // ---- Paint the sections, clipped to the scrolled area ----
    let painter = ui.painter().with_clip_rect(view.intersect(ui.clip_rect()));
    for pnt in &l.paints {
        if let Paint::Fill(rc, c) = pnt {
            painter.rect_filled(snap(rc.translate(o.to_vec2())), 0.0, *c);
        }
    }
    if let Some((_, rect)) = hovered_row {
        painter.rect_filled(rect, 0.0, t.left_bg);
    }
    for (inside, cells) in &tables {
        list::paint_header(inside, cells);
    }
    for pnt in &l.paints {
        match pnt {
            Paint::Fill(..) => {}
            Paint::Border(rc, c) => {
                painter.rect_stroke(
                    snap(rc.translate(o.to_vec2())),
                    0.0,
                    Stroke::new(1.0, *c),
                    StrokeKind::Inside,
                );
            }
            Paint::Line(a, b, c) => {
                painter.line_segment([to_screen(*a), to_screen(*b)], Stroke::new(1.0, *c));
            }
            Paint::Chip(rc, state) => {
                let rc = snap(rc.translate(o.to_vec2()));
                let (fill, border) = match state {
                    ChipState::Plain => (t.left_bg, t.border),
                    ChipState::On => (t.tint, t.accent),
                    ChipState::Off => (t.content_bg, t.border),
                };
                painter.rect_filled(rc, CornerRadius::same(10), fill);
                painter.rect_stroke(
                    rc,
                    CornerRadius::same(10),
                    Stroke::new(1.0, border),
                    StrokeKind::Inside,
                );
            }
            Paint::Arrow(c, open) => arrow(&painter, to_screen(*c), *open, t.arrow),
            Paint::Icon(rc, id) => {
                let at = snap(rc.translate(o.to_vec2()));
                if let Some(ic) = icon(id)
                    && view.contains_rect(at)
                {
                    crate::icons::draw(ui, ic, at, Color32::WHITE);
                }
            }
            Paint::ItemIcon(rc, key) => {
                // Drawn whole or not at all, as the category icons are: the icon layer draws
                // unclipped.
                let at = snap(rc.translate(o.to_vec2()));
                if let Some(k) = item_icon(key)
                    && view.contains_rect(at)
                {
                    crate::appicons::draw(ui, &k, at);
                }
            }
            Paint::HintMark(c) => hint_mark(&painter, to_screen(*c), t.text_dim),
            Paint::Trend(rc, values) => {
                // The last value at the right edge; a minute fills the width.
                let rc = snap(rc.translate(o.to_vec2()));
                painter.rect_filled(rc, CornerRadius::same(2), t.track);
                let step = rc.width() / TREND_N as f32;
                for (n, v) in values.iter().rev().take(TREND_N).enumerate() {
                    let x = rc.max.x - n as f32 * step;
                    let h = rc.height() * v.clamp(0.0, 1.0);
                    painter.rect_filled(
                        Rect::from_min_max(pos2(x - step, rc.max.y - h), pos2(x, rc.max.y)),
                        CornerRadius::ZERO,
                        t.accent,
                    );
                }
                painter.rect_stroke(
                    rc,
                    CornerRadius::same(2),
                    Stroke::new(1.0, t.border),
                    StrokeKind::Inside,
                );
            }
            Paint::Bar(rc, share) => {
                // The track in the app's scroll-bar colour, outlined so it shows on white; the
                // used part in the accent.
                let rc = snap(rc.translate(o.to_vec2()));
                painter.rect_filled(rc, CornerRadius::same(2), t.track);
                let used = rc.width() * share.clamp(0.0, 1.0);
                if used >= 1.0 {
                    painter.rect_filled(
                        Rect::from_min_size(rc.min, vec2(used.round(), rc.height())),
                        CornerRadius::same(2),
                        t.accent,
                    );
                }
                painter.rect_stroke(
                    rc,
                    CornerRadius::same(2),
                    Stroke::new(1.0, t.border),
                    StrokeKind::Inside,
                );
            }
        }
    }
    // The selection, under its text.
    if let Some(picked) = &v.sel {
        let places = picked.places(page, &orders);
        for run in &l.runs {
            let shown = run.galley.text().chars().count();
            if let Some(range) = picked
                .sel
                .range(places[run.piece], run.whole.unwrap_or(shown))
            {
                // A stand-in is selected whole, however little of its piece is.
                let range = match run.whole {
                    Some(_) if range.start < range.end => 0..shown,
                    _ => range,
                };
                for rc in range_rects(&run.galley, range) {
                    painter.rect_filled(
                        rc.translate(to_screen(run.pos).to_vec2()),
                        0.0,
                        t.text_select,
                    );
                }
            }
        }
    }
    for run in &l.runs {
        let at = to_screen(run.pos);
        if at.y > view.max.y || at.y + run.galley.size().y < view.min.y {
            continue;
        }
        if lit.contains(&run.piece) {
            painter.galley_with_override_text_color(at, run.galley.clone(), t.panel_text);
        } else {
            painter.galley(at, run.galley.clone(), t.text);
        }
    }
    if let Some((rect, hov)) = row_button {
        copy_button(ui, rect, None, hov);
    }

    // Where the keys are.
    if let Some(place) = v
        .place
        .filter(|_| has_keys && keys_used && v.menu.is_none())
    {
        let at = stops[place.index()].place(place.part);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(view));
        inside.set_clip_rect(view.intersect(ui.clip_rect()));
        let at = snap(at.translate(o.to_vec2()));
        list::focus_mark(&inside, at, t.panel_text);
    }

    // The scroll bar.
    if max_scroll > 0.0 {
        let track = Rect::from_min_max(pos2(view.max.x, view.min.y), pos2(r.max.x, r.max.y));
        w::fill_px(ui, track, t.track);
        let th = (track.height() * view.height() / l.height).max(24.0);
        let span = track.height() - th;
        let ty = track.min.y + span * v.scroll / max_scroll;
        let thumb = Rect::from_min_size(pos2(track.min.x + 2.0, ty), vec2(SB_W - 4.0, th));
        let sr = ui.interact(
            track,
            ui.scope_id().with("facts-sb"),
            Sense::CLICK | Sense::DRAG,
        );
        if sr.drag_started()
            && let Some(p) = sr.interact_pointer_pos()
        {
            v.thumb_grab = Some(if thumb.contains(p) {
                p.y - thumb.min.y
            } else {
                th / 2.0
            });
        }
        if let (Some(grab), Some(p)) = (v.thumb_grab, sr.interact_pointer_pos())
            && sr.dragged()
        {
            v.scroll =
                ((p.y - grab - track.min.y) / span.max(1.0) * max_scroll).clamp(0.0, max_scroll);
        }
        if sr.drag_stopped() {
            v.thumb_grab = None;
        }
        ui.painter()
            .rect_filled(snap(thumb), CornerRadius::same(3), t.thumb);
    }

    // The hover explanation and the context menu, above everything.
    if let Some((at, text)) = hint_shown
        && v.menu.is_none()
    {
        tooltip(ui, at, &text);
    }
    if let Some(menu) = v.menu.take() {
        let (open, copied) = context_menu(ui, page, &orders, &texts, menu, v, frame);
        v.menu = open;
        if let Some((text, what)) = copied {
            copy_to(text, what, v);
        }
    }
    // The box that saves, over the whole window.
    if v.saving.show(ui, &mut v.hide_private) {
        v.flash = Some(("Saved".into(), now));
    }
    asked
}

/// The piece a stop's part is, else a row's value.
fn stop_piece(stop: &stops::Stop, part: Option<usize>) -> Option<Piece> {
    match (stop.at, part) {
        (stops::At::Fact { i }, Some(k)) => Some(Piece::Chip(stop.s, i, k)),
        (stops::At::Row { i, r }, Some(c)) => Some(Piece::Cell(stop.s, i, r, c)),
        _ => None,
    }
}

/// What a copy of `stop`, or of its part, has, and what it is called: what the mouse's copy
/// button or menu gives there.
fn stop_text(
    page: &Page,
    stop: &stops::Stop,
    part: Option<usize>,
    hide: bool,
) -> (String, &'static str) {
    if let Some(piece) = stop_piece(stop, part) {
        return (copy::piece_text(page, piece, hide), "the value");
    }
    match stop.at {
        stops::At::Head => (copy::section_text(page, stop.s, hide), "the section"),
        stops::At::Fact { i } => (copy::item_text(page, stop.s, i, hide), "the line"),
        stops::At::Row { i, r } => (copy::table_row_text(page, stop.s, i, r, hide), "the line"),
    }
}

/// `picked` with its end moved to `to`, on the page as shown in `orders`.
fn extended(picked: &Picked, page: &Page, orders: &Orders, to: Caret) -> Picked {
    let mut out = picked.rebased(page, orders);
    out.sel.focus = to;
    out
}

/// The piece of text right under `p`, if any.
fn piece_at(l: &Layout, p: Pos2) -> Option<usize> {
    l.runs
        .iter()
        .find(|r| {
            Rect::from_min_size(r.pos, r.galley.size())
                .expand(2.0)
                .contains(p)
        })
        .map(|r| r.piece)
}

/// What a menu item copied: the text, and what it was ("the row").
type Copied = Option<(String, &'static str)>;

/// The context menu at `menu.pos`, on `page` as shown in `orders`: returns it again while it stays
/// open, and what an item copied.
fn context_menu(
    ui: &Ui,
    page: &Page,
    orders: &Orders,
    texts: &[&str],
    mut menu: Menu,
    v: &mut View,
    frame: u64,
) -> (Option<Menu>, Copied) {
    let t = theme::get();
    let hide = v.hide_private;
    let has_sel = v.sel.as_ref().is_some_and(|p| !p.sel.is_empty());
    let pieces = copy::pieces(page);
    // (label, enabled, what it does)
    enum Do {
        CopySel,
        Value(usize),
        Row(usize, usize, Option<usize>),
        Section(usize),
        Page,
        SaveSection(usize),
        SavePage,
        SelectAll,
    }
    let mut items: Vec<(&str, Option<Do>)> = Vec::new();
    if has_sel {
        items.push(("Copy selection", Some(Do::CopySel)));
    }
    let (value, row, section) = match menu.target {
        Target::Item { piece, s, i, row } => {
            // The value: the piece under the pointer, else the row's value.
            let place = |p: Piece| pieces.iter().position(|(q, _)| *q == p);
            let value = piece
                .filter(|p| !matches!(p, Piece::Label(..)))
                .and_then(|p| place(orders.shown_piece(p)))
                .or_else(|| pieces.iter().position(|(p, _)| *p == Piece::Value(s, i)));
            let row = row.map(|r| orders.shown_row(s, i, r));
            (value, Some((s, i, row)), Some(s))
        }
        Target::Section(s) => (None, None, Some(s)),
        Target::Page => (None, None, None),
    };
    items.push(("Copy value", value.map(Do::Value)));
    items.push(("Copy row", row.map(|(s, i, r)| Do::Row(s, i, r))));
    items.push(("Copy section", section.map(Do::Section)));
    items.push(("Copy page", Some(Do::Page)));
    items.push(("", None));
    items.push(("Save section...", section.map(Do::SaveSection)));
    items.push(("Save page...", Some(Do::SavePage)));
    items.push(("", None));
    items.push(("Select all", Some(Do::SelectAll)));

    let (iw, ih) = (180.0, 24.0);
    let h: f32 = items
        .iter()
        .map(|(l, _)| if l.is_empty() { 9.0 } else { ih })
        .sum::<f32>()
        + 8.0;
    let screen = ui.ctx().content_rect();
    let mut pos = menu.pos;
    pos.x = pos.x.min(screen.max.x - iw - 4.0);
    pos.y = pos.y.min(screen.max.y - h - 4.0);
    let rect = Rect::from_min_size(pos, vec2(iw, h));
    // The keys go through the items that do something, past the line between them.
    let can: Vec<usize> = (0..items.len()).filter(|n| items[*n].1.is_some()).collect();
    let (up, down, enter, moved) = ui.input_mut(|i| {
        let mut key = |k| i.consume_key(Modifiers::NONE, k);
        let (up, down) = (key(Key::ArrowUp), key(Key::ArrowDown));
        let enter = key(Key::Enter) | key(Key::Space);
        (up, down, enter, i.pointer.delta() != egui::Vec2::ZERO)
    });
    // By the keys the first one that does something is lit at once.
    let on = menu
        .hi
        .map(|n| can.iter().position(|c| *c >= n).unwrap_or(0));
    let on = match on {
        _ if down => Some(on.map_or(0, |k| (k + 1) % can.len())),
        _ if up => Some(on.map_or(can.len() - 1, |k| (k + can.len() - 1) % can.len())),
        // The pointer takes over.
        _ if moved => None,
        on => on,
    };
    menu.hi = on.map(|k| can[k]);
    let mut picked = menu.hi.filter(|_| enter);
    let mut result: Option<Copied> = None;
    egui::Area::new(Id::unique("facts-menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ui.ctx(), |ui| {
            let id = Id::unique("facts-menu-items");
            ui.interact(rect, id, Sense::hover());
            ui.ctx().accesskit_node_builder(id, |b| {
                b.set_role(Role::Menu);
                b.set_label("Copy");
                b.set_bounds(list::bounds(rect));
            });
            let inside = egui::UiBuilder::new()
                .max_rect(rect)
                .accessibility_parent(id);
            let ui = &mut ui.new_child(inside);
            let p = ui.painter();
            p.rect_filled(
                rect.translate(vec2(2.0, 2.0)),
                0.0,
                Color32::from_black_alpha(40),
            );
            p.rect_filled(rect, 0.0, t.content_bg);
            p.rect_stroke(rect, 0.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
            let mut y = rect.min.y + 4.0;
            for (n, (label, act)) in items.iter().enumerate() {
                if label.is_empty() {
                    p.line_segment(
                        [
                            pos2(rect.min.x + 8.0, y + 4.5),
                            pos2(rect.max.x - 8.0, y + 4.5),
                        ],
                        Stroke::new(1.0, t.border),
                    );
                    y += 9.0;
                    continue;
                }
                let ir = Rect::from_min_size(pos2(rect.min.x + 1.0, y), vec2(iw - 2.0, ih));
                let resp = ui.interact(ir, Id::unique(("facts-menu-item", n)), Sense::CLICK);
                let on = act.is_some();
                resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, on, *label));
                let lit = menu.hi == Some(n);
                if lit {
                    // The keys stay with the page; a screen reader follows the item.
                    ui.ctx().set_accesskit_focus(resp.id);
                }
                let hot = on && (lit || (menu.hi.is_none() && resp.hovered()));
                if hot {
                    p.rect_filled(ir, 0.0, t.select);
                }
                let fg = if hot {
                    t.select_text
                } else if on {
                    t.text
                } else {
                    t.text_dim
                };
                p.text(
                    pos2(ir.min.x + 12.0, ir.center().y),
                    Align2::LEFT_CENTER,
                    *label,
                    font(TEXT_PX),
                    fg,
                );
                if resp.clicked() {
                    picked = Some(n);
                }
                if let Some(act) = act
                    && picked == Some(n)
                {
                    result = Some(match act {
                        Do::CopySel => v
                            .sel
                            .as_ref()
                            .map(|p| (p.text(page, orders, hide), "the selection")),
                        Do::Value(n) => {
                            Some((copy::piece_text(page, pieces[*n].0, hide), "the value"))
                        }
                        Do::Row(s, i, None) => {
                            Some((copy::item_text(page, *s, *i, hide), "the line"))
                        }
                        Do::Row(s, i, Some(r)) => {
                            Some((copy::table_row_text(page, *s, *i, *r, hide), "the line"))
                        }
                        Do::Section(s) => Some((copy::section_text(page, *s, hide), "the section")),
                        Do::Page => Some((copy::page_text(page, hide), "the page")),
                        Do::SaveSection(s) => {
                            v.offer_section(page, *s);
                            None
                        }
                        Do::SavePage => {
                            v.offer_page(page);
                            None
                        }
                        Do::SelectAll => {
                            v.sel = Some(Picked::new(Selection::all(texts), orders));
                            None
                        }
                    });
                }
                y += ih;
            }
        });
    if let Some(copied) = result {
        // An item was chosen: the menu closes.
        return (None, copied);
    }
    // A press anywhere else closes it (not the press that opened it).
    let pressed = ui.input(|i| i.pointer.any_pressed());
    let inside = ui
        .input(|i| i.pointer.interact_pos())
        .is_some_and(|p| rect.contains(p));
    if pressed && !inside && frame != menu.frame {
        return (None, None);
    }
    (Some(menu), None)
}

/// A small copy button: two overlapping sheets, with a label when there is room.
fn copy_button(ui: &Ui, r: Rect, label: Option<&str>, hovered: bool) {
    let t = theme::get();
    let p = ui.painter();
    if hovered {
        p.rect_filled(r, CornerRadius::same(3), t.button_hover_bg);
        p.rect_stroke(
            r,
            CornerRadius::same(3),
            Stroke::new(1.0, t.button_hover_border),
            StrokeKind::Inside,
        );
    }
    let c = if hovered { t.text } else { t.text_dim };
    let left = r.min.x + 6.0;
    let top = (r.center().y - 6.0).round();
    let back = Rect::from_min_size(pos2(left + 3.0, top), vec2(8.0, 9.0));
    let front = Rect::from_min_size(pos2(left, top + 3.0), vec2(8.0, 9.0));
    p.rect_stroke(snap(back), 0.0, Stroke::new(1.0, c), StrokeKind::Inside);
    p.rect_filled(
        snap(front),
        0.0,
        if hovered {
            t.button_hover_bg
        } else {
            t.left_bg
        },
    );
    p.rect_stroke(snap(front), 0.0, Stroke::new(1.0, c), StrokeKind::Inside);
    if let Some(label) = label {
        p.text(
            pos2(left + 17.0, r.center().y),
            Align2::LEFT_CENTER,
            label,
            font(TEXT_PX),
            c,
        );
    }
}

/// A fold arrow: pointing right when folded, down when open.
fn arrow(p: &egui::Painter, c: Pos2, open: bool, col: Color32) {
    let pts = if open {
        vec![
            c + vec2(-4.0, -2.0),
            c + vec2(4.0, -2.0),
            c + vec2(0.0, 3.0),
        ]
    } else {
        vec![
            c + vec2(-2.0, -4.0),
            c + vec2(3.0, 0.0),
            c + vec2(-2.0, 4.0),
        ]
    };
    p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}

/// The mark after a label that has an explanation: a small circled "i".
fn hint_mark(p: &egui::Painter, c: Pos2, col: Color32) {
    p.circle_stroke(c, 5.0, Stroke::new(1.0, col));
    p.text(c, Align2::CENTER_CENTER, "i", font(9.0), col);
}

/// A check box's tick, in a 12 px box.
fn tick(ui: &Ui, b: Rect, c: Color32) {
    let p = ui.painter();
    let o = b.min;
    p.line_segment(
        [o + vec2(2.5, 6.0), o + vec2(5.0, 8.5)],
        Stroke::new(1.5, c),
    );
    p.line_segment(
        [o + vec2(5.0, 8.5), o + vec2(9.5, 3.5)],
        Stroke::new(1.5, c),
    );
}

/// A hover explanation: wrapped text in a bordered box near `at`.
fn tooltip(ui: &Ui, at: Pos2, text: &str) {
    let t = theme::get();
    let g = ui
        .painter()
        .layout(text.to_string(), font(TEXT_PX), t.text, 320.0);
    let size = g.size() + vec2(16.0, 10.0);
    let screen = ui.ctx().content_rect();
    let pos = pos2(
        at.x.min(screen.max.x - size.x - 4.0),
        if at.y + size.y > screen.max.y - 4.0 {
            at.y - size.y - 30.0
        } else {
            at.y
        },
    );
    egui::Area::new(Id::unique("facts-tip"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            let r = Rect::from_min_size(pos, size);
            let p = ui.painter();
            p.rect_filled(
                r.translate(vec2(2.0, 2.0)),
                0.0,
                Color32::from_black_alpha(40),
            );
            p.rect_filled(r, 0.0, t.content_bg);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, t.border), StrokeKind::Inside);
            p.galley(pos + vec2(8.0, 5.0), g, t.text);
        });
}

#[cfg(test)]
mod access_pages;
#[cfg(test)]
mod access_tests;
// The box is drawn by Windows (text.rs).
#[cfg(all(test, windows))]
mod save_tests;
#[cfg(test)]
mod size_tests;
#[cfg(test)]
mod sort_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_sysinfo::Column;

    #[test]
    fn a_table_fills_its_card_through_its_widest_text_column() {
        let cols = [
            Column::new("Slot"),
            Column::new("Width").right(),
            Column::new("Type"),
        ];
        // The widest text column takes the room left; numbers keep their own width.
        assert_eq!(
            table_widths(&[60.0, 300.0, 120.0], &cols, 700.0),
            [60.0, 300.0, 340.0]
        );
        // Of two equally wide, the first.
        assert_eq!(
            table_widths(&[90.0, 40.0, 90.0], &cols, 300.0),
            [170.0, 40.0, 90.0]
        );
        // A column marked to fill takes it, number or not.
        let marked = [Column::new("A"), Column::new("B").right().fill()];
        assert_eq!(table_widths(&[100.0, 50.0], &marked, 400.0), [100.0, 300.0]);
        // Only numbers: the widest of them.
        let numbers = [Column::new("Start").right(), Column::new("End").right()];
        assert_eq!(table_widths(&[80.0, 90.0], &numbers, 200.0), [80.0, 120.0]);
        // Wider than the card: its own widths.
        assert_eq!(
            table_widths(&[400.0, 50.0, 400.0], &cols, 700.0),
            [400.0, 50.0, 400.0]
        );
        // The widths always add up to the room, to the pixel.
        let w = table_widths(&[61.0, 33.0, 47.0], &cols, 512.0);
        assert_eq!(w.iter().sum::<f32>(), 512.0);
        assert!(table_widths(&[], &[], 300.0).is_empty());
    }

    #[test]
    fn a_place_in_a_dash_is_its_piece_start_or_end() {
        // A cell that says "not reported" shows a dash: its left half is the start, its right
        // half the end, so a click or drag selects the words whole.
        assert_eq!(piece_place(0, Some(12)), 0);
        assert_eq!(piece_place(1, Some(12)), 12);
        assert_eq!(piece_place(5, None), 5);
        assert_eq!(piece_place(0, Some(0)), 0);
    }

    fn sections(keys: &[&str]) -> Page {
        Page {
            id: "network".into(),
            title: "Network".into(),
            note: None,
            sections: keys
                .iter()
                .map(|k| {
                    let s = mcl_sysinfo::Section::new(*k)
                        .key(*k)
                        .row(mcl_sysinfo::Row::new("Label", format!("row of {k}")));
                    if *k == "others" { s.closed() } else { s }
                })
                .collect(),
        }
    }

    /// Draws `page` for one frame, with a click at `click`; what it drew, by place.
    fn frame(ctx: &egui::Context, v: &mut View, page: &Page, click: Option<Pos2>) -> Vec<String> {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let run = |v: &mut View, events: Vec<Event>| {
            let input = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                show(ui, area, page, v, &|_| None, &|_| None);
            });
            // No painter here: nothing uploads the font's texture.
            out.textures_delta.clear();
            let mut texts = Vec::new();
            for s in out.shapes {
                if let egui::Shape::Text(t) = s.shape {
                    texts.push(t.galley.text().to_string());
                }
            }
            texts
        };
        if let Some(pos) = click {
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(v, vec![Event::PointerMoved(pos)]);
            run(v, vec![button(true)]);
            run(v, vec![button(false)]);
        }
        run(v, Vec::new())
    }

    /// A section that starts folded opens with a click, and stays as the user left it when
    /// another section (an adapter that connects) comes before it.
    #[test]
    fn a_folded_section_opens_and_is_remembered_by_its_key() {
        let ctx = egui::Context::default();
        let mut v = View {
            demo: Demo::default(),
            ..View::default()
        };
        let has = |t: &[String], what: &str| t.iter().any(|x| x == what);
        let two = sections(&["pc", "others"]);
        let t = frame(&ctx, &mut v, &two, None);
        assert!(has(&t, "row of pc") && !has(&t, "row of others"), "{t:?}");
        // The second heading: under the title band, the first card and the gap.
        let first = CARD_HEAD + 4.0 + ROW_H + 6.0 + CARD_GAP;
        let at = pos2(200.0, HEAD_H + first + CARD_HEAD / 2.0);
        let t = frame(&ctx, &mut v, &two, Some(at));
        assert!(has(&t, "row of others"), "{t:?}");
        let t = frame(&ctx, &mut v, &sections(&["pc", "new", "others"]), None);
        assert!(has(&t, "row of new") && has(&t, "row of others"), "{t:?}");
        // Folding an open one is remembered the same way.
        let at = pos2(200.0, HEAD_H + CARD_HEAD / 2.0);
        let t = frame(&ctx, &mut v, &two, Some(at));
        assert!(!has(&t, "row of pc") && has(&t, "row of others"), "{t:?}");
    }

    /// A row's graph takes the room of a bar and starts where the section's bars do.
    #[test]
    fn graphs_and_bars_line_up() {
        let ctx = egui::Context::default();
        let page = Page {
            sections: vec![
                mcl_sysinfo::Section::new("S")
                    .row(mcl_sysinfo::Row::new("A", "short").bar(0.5))
                    .row(mcl_sysinfo::Row::new("B", "a longer value").trend(vec![0.5, 1.0])),
            ],
            ..Page::default()
        };
        let mut at = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let l = layout(ui, &page, 800.0, &|_| false, &|_, _| None);
            at = l
                .paints
                .iter()
                .filter_map(|p| match p {
                    Paint::Bar(rc, _) | Paint::Trend(rc, _) => Some((rc.min.x, rc.width())),
                    _ => None,
                })
                .collect();
        });
        out.textures_delta.clear();
        assert_eq!(at.len(), 2);
        assert_eq!(at[0], at[1]);
    }
}
