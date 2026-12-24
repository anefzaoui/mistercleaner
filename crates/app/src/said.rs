//! Words drawn on a page, told to screen readers too (#221): the pages draw their text as pictures
//! at exact places, which a reader finds only where a node of the window's tree says them. A word
//! drawn without one is there for people who see it alone.
//!
//! `key` is each one's own in the window and stays when its words change: a reader then hears that
//! the same line reads differently now.

use std::fmt::Debug;
use std::hash::Hash;

use egui::accesskit::{Live, Role};
use egui::{Id, Rect, Sense, Ui, WidgetInfo};

fn node(ui: &Ui, key: impl Hash + Debug, at: Rect, role: Role, words: &str) -> Id {
    let id = Id::unique(("mcl-said", key));
    ui.interact(at, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(role, true, words));
    id
}

/// A line of text drawn at `at`.
pub fn label(ui: &Ui, key: impl Hash + Debug, at: Rect, words: &str) {
    node(ui, key, at, Role::Label, words);
}

/// What came of something, or how it goes: a reader says it when it appears and when it changes.
pub fn news(ui: &Ui, key: impl Hash + Debug, at: Rect, words: &str) {
    let id = node(ui, key, at, Role::Label, words);
    announce(ui, id);
}

/// The title of a page: a reader's key for headings goes to it.
pub fn heading(ui: &Ui, key: impl Hash + Debug, at: Rect, words: &str) {
    let id = node(ui, key, at, Role::Heading, words);
    ui.ctx().accesskit_node_builder(id, |b| b.set_level(1));
}

/// A reader says what `id` is called when that changes, wherever it is reading.
pub fn announce(ui: &Ui, id: Id) {
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_live(Live::Polite));
}
