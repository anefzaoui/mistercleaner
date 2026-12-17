//! Options: the settings pages.

use egui::{Rect, Ui};

use super::heading;
use crate::nav::Page;

pub fn options_page(ui: &mut Ui, r: Rect, pg: Page) {
    heading(
        ui,
        r,
        pg.label,
        "Placeholder: these settings come with the features they change.",
    );
}
