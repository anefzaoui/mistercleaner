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

/// Lays the page out for a scrolled area `width` wide.
fn layout(ui: &Ui, page: &Page, width: f32, folded: &dyn Fn(usize) -> bool) -> Layout {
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
        if let Some(icon) = &sec.icon {
            l.paints.push(Paint::Icon(
                Rect::from_min_size(pos2(tx, y + 7.0), vec2(16.0, 16.0)),
                icon.clone(),
            ));
            tx += 22.0;
        }
        let g = p.layout_no_wrap(sec.title.clone(), bold(TEXT_PX), t.text);
        let ty = (y + (CARD_HEAD - g.size().y) / 2.0).round();
        l.runs.push(Run {
            piece: idx[&Piece::Heading(s)],
            pos: pos2(tx, ty),
            galley: g,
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
            for (i, item) in sec.items.iter().enumerate() {
                match item {
                    Item::Row(r) => {
                        let lc = if r.link.is_some() {
                            t.group_text
                        } else {
                            t.panel_dim
                        };
                        let lg = text(&r.label, lc);
                        let vc = if r.missing { t.text_dim } else { t.panel_text };
                        let vg = p.layout(
                            r.value.clone(),
                            font(TEXT_PX),
                            vc,
                            (x1 - ROW_BUTTON - vx).max(60.0),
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
                        });
                        l.runs.push(Run {
                            piece: idx[&Piece::Value(s, i)],
                            pos: pos2(vx, y + pad),
                            galley: vg,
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
                        });
                        let (mut cx, mut cy) = (vx, y + 1.0);
                        for (k, chip) in c.chips.iter().enumerate() {
                            let col = if chip.state == ChipState::Off {
                                t.text_dim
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
                        let cells: Vec<Vec<Arc<Galley>>> = tb
                            .rows
                            .iter()
                            .map(|r| {
                                (0..tb.columns.len())
                                    .map(|c| {
                                        text(r.get(c).map_or("", String::as_str), t.panel_text)
                                    })
                                    .collect()
                            })
                            .collect();
                        let widths: Vec<f32> = (0..tb.columns.len())
                            .map(|c| {
                                let w = cells
                                    .iter()
                                    .map(|r| r[c].size().x)
                                    .fold(heads[c].size().x, f32::max);
                                (w + 20.0).round()
                            })
                            .collect();
                        let right = (tx + widths.iter().sum::<f32>()).min(x1 - 16.0);
                        let hrow = Rect::from_min_max(pos2(tx, y), pos2(right, y + 24.0));
                        l.paints.push(Paint::Fill(hrow, t.left_bg));
                        l.paints.push(Paint::Line(
                            pos2(tx, hrow.max.y - 0.5),
                            pos2(right, hrow.max.y - 0.5),
                            t.border,
                        ));
                        let mut place = |row: usize, gs: &[Arc<Galley>], top: f32, h: f32| {
                            let mut cx = tx;
                            for (c, g) in gs.iter().enumerate() {
                                let gx = if tb.columns[c].right {
                                    cx + widths[c] - 10.0 - g.size().x
                                } else {
                                    cx + 10.0
                                };
                                l.runs.push(Run {
                                    piece: idx[&Piece::Cell(s, i, row, c)],
                                    pos: pos2(gx.round(), (top + (h - g.size().y) / 2.0).round()),
                                    galley: g.clone(),
                                });
                                cx += widths[c];
                            }
                        };
                        place(0, &heads, y, 24.0);
                        let mut cx = tx;
                        for (c, col) in tb.columns.iter().enumerate() {
                            l.hots.push(Hot {
                                s,
                                rect: Rect::from_min_size(pos2(cx, y), vec2(widths[c], 24.0)),
                                kind: HotKind::Column {
                                    hint: col.hint.clone(),
                                },
                            });
                            cx += widths[c];
                        }
                        y += 24.0;
                        for (r, gs) in cells.iter().enumerate() {
                            place(r + 1, gs, y, ROW_H);
                            l.hots.push(Hot {
                                s,
                                rect: Rect::from_min_max(pos2(tx, y), pos2(right, y + ROW_H)),
                                kind: HotKind::TableRow { i, r: r + 1 },
                            });
                            y += ROW_H;
                        }
                        y += 4.0;
                    }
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
    Some(Caret::new(run.piece, c.index.0))
}

/// What the page asks of its caller.
pub enum Asked {
    /// A Summary line was clicked: open this category.
    Open(String),
}

fn snap(r: Rect) -> Rect {
    Rect::from_min_max(r.min.round(), r.max.round())
}
