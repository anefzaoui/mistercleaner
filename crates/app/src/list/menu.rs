//! A list's context menu: opened by a right-click over the rows, Shift+F10 or the Menu key; its
//! items act on the list's selection. Up and Down move through it, Enter or Space picks, Escape
//! or a press anywhere else closes it.

use egui::{Id, Key, Order, Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::text::{self, UI};
use crate::theme;

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Tick the selected rows.
    Check,
    /// Untick the selected rows.
    Uncheck,
    /// Tick every row of the selected rows' groups.
    CheckGroup,
    /// Untick every row of the selected rows' groups.
    UncheckGroup,
    /// Tick every row of the list.
    CheckAll,
    /// Tick every row of the selected rows' kinds.
    CheckKind,
    /// Untick every row of the list.
    UncheckAll,
    /// Untick every row of the selected rows' kinds.
    UncheckKind,
    /// Write the whole list to a text file.
    SaveText,
    /// Put the selected rows on the clipboard as text, in the order shown.
    Copy,
    /// Show the files the row stands for.
    ShowFiles,
    /// Show the registry entries the row stands for.
    ShowEntries,
    /// Put the selected cleans' files back.
    Undo,
    /// Delete the selected cleans' kept files.
    DeleteForGood,
}

impl Command {
    pub fn label(self) -> &'static str {
        match self {
            Command::Check => "Check",
            Command::Uncheck => "Uncheck",
            Command::CheckGroup => "Check all in group",
            Command::UncheckGroup => "Uncheck all in group",
            Command::CheckAll => "Select All",
            Command::CheckKind => "Select All of Type",
            Command::UncheckAll => "Deselect All",
            Command::UncheckKind => "Deselect All of Type",
            Command::SaveText => "Save to text file",
            Command::Copy => "Copy",
            Command::ShowFiles => "Show files",
            Command::ShowEntries => "Show entries",
            Command::Undo => "Undo",
            Command::DeleteForGood => "Delete for good now",
        }
    }

    /// The key that does the same, shown at the item's right.
    fn shortcut(self) -> &'static str {
        match self {
            Command::Copy => "Ctrl+C",
            Command::ShowFiles | Command::ShowEntries => "Enter",
            _ => "",
        }
    }
}

/// An item's height, and the menu's padding inside its border.
const ITEM_H: f32 = 22.0;
const PAD: f32 = 2.0;
/// Space left of a label, between a label and its shortcut, and right of the shortcut.
const LEFT: f32 = 24.0;
const GAP: f32 = 32.0;
const RIGHT: f32 = 16.0;

/// The open menu.
#[derive(Clone, Debug)]
pub(super) struct Open {
    /// Its top-left corner (moved inside the window when it would cross an edge).
    pub at: Pos2,
    /// The item under the pointer or the keys.
    pub hi: Option<usize>,
    /// Where it was drawn last: a press outside closes it.
    pub rect: Option<Rect>,
}

impl Open {
    /// Opened at `at`; by the keys (`by_keys`), its first item is lit at once.
    pub fn new(at: Pos2, by_keys: bool) -> Open {
        Open {
            at,
            hi: by_keys.then_some(0),
            rect: None,
        }
    }
}

/// What the menu did this frame.
pub(super) enum Menu {
    Stays,
    Closed,
    Picked(Command),
}

/// Draws the open menu with `items` and runs its keys and clicks.
pub(super) fn show(ui: &Ui, id: Id, open: &mut Open, items: &[Command]) -> Menu {
    let t = theme::get();
    let (escape, up, down, enter) = ui.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
            i.consume_key(egui::Modifiers::NONE, Key::Enter)
                || i.consume_key(egui::Modifiers::NONE, Key::Space),
        )
    });
    if escape || items.is_empty() {
        return Menu::Closed;
    }
    let n = items.len();
    if down {
        open.hi = Some(open.hi.map_or(0, |h| (h + 1) % n));
    }
    if up {
        open.hi = Some(open.hi.map_or(n - 1, |h| (h + n - 1) % n));
    }
    if enter && let Some(h) = open.hi {
        return Menu::Picked(items[h]);
    }
    let label_w = items
        .iter()
        .map(|c| text::width(ui, c.label(), UI))
        .fold(0.0, f32::max);
    let keys_w = items
        .iter()
        .map(|c| text::width(ui, c.shortcut(), UI))
        .fold(0.0, f32::max);
    let w = (LEFT + label_w + if keys_w > 0.0 { GAP + keys_w } else { 0.0 } + RIGHT).ceil();
    let size = vec2(w + 2.0 * PAD, n as f32 * ITEM_H + 2.0 * PAD);
    // Inside the window: moved left or up where it would cross the right or bottom edge.
    let screen = ui.ctx().content_rect();
    let at = pos2(
        open.at.x.min(screen.right() - size.x).max(screen.left()),
        open.at.y.min(screen.bottom() - size.y).max(screen.top()),
    );
    let rect = Rect::from_min_size(at, size);
    open.rect = Some(rect);
    let mut picked = None;
    egui::Area::new(id.with("menu"))
        .order(Order::Foreground)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            ui.allocate_exact_size(size, Sense::hover());
            let fill = |r: Rect, c| crate::widgets::fill_px(ui, r, c);
            fill(rect, t.border);
            fill(rect.shrink(1.0), t.content_bg);
            for (k, c) in items.iter().enumerate() {
                let item = Rect::from_min_size(
                    pos2(at.x + PAD, at.y + PAD + k as f32 * ITEM_H),
                    vec2(w, ITEM_H),
                );
                let resp = ui.interact(item, id.with(("menu-item", k)), Sense::click());
                if resp.hovered() {
                    open.hi = Some(k);
                }
                if resp.clicked() {
                    picked = Some(*c);
                }
                let lit = open.hi == Some(k);
                let (fg, dim, bg) = if lit {
                    (t.select_text, t.select_text, t.select)
                } else {
                    // The shortcut in the lists' dim text, which reads at 4.5:1.
                    (t.text, t.panel_dim, t.content_bg)
                };
                if lit {
                    fill(item, bg);
                }
                text::draw(
                    ui,
                    pos2(item.left() + LEFT, item.top() + 4.0),
                    c.label(),
                    UI,
                    fg,
                    bg,
                );
                if !c.shortcut().is_empty() {
                    text::draw_right(
                        ui,
                        item.right() - RIGHT,
                        item.top() + 4.0,
                        c.shortcut(),
                        UI,
                        dim,
                        bg,
                    );
                }
            }
        });
    match picked {
        Some(c) => Menu::Picked(c),
        None => Menu::Stays,
    }
}
