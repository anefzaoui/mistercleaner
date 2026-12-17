//! What a System Info category shows: a page of sections, each a list of rows (a label and a
//! value), chip lists (short facts) and tables. The app draws any page with one view; a new
//! category only builds its [`Page`].

/// One category's page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Page {
    /// The category's id (`cpu`, `summary`...), as nav.rs names it.
    pub id: String,
    pub title: String,
    pub sections: Vec<Section>,
}

/// A group of facts under a heading; the view can fold it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Section {
    pub title: String,
    /// A category whose icon the heading shows (Summary's blocks), by its id.
    pub icon: Option<String>,
    pub items: Vec<Item>,
}

/// One fact or group of facts in a section.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Row(Row),
    Chips(Chips),
    Table(Table),
}
