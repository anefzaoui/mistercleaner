//! What a System Info category shows: a page of sections, each a list of rows (a label and a
//! value), chip lists (short facts) and tables. The app draws any page with one view; a new
//! category only builds its [`Page`].

/// One category's page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Page {
    /// The category's id (`cpu`, `summary`...), as nav.rs names it.
    pub id: String,
    pub title: String,
    /// How old the values are, when they are an earlier look's and new ones are being read
    /// ([`Page::from_before`]).
    pub note: Option<String>,
    pub sections: Vec<Section>,
}

impl Page {
    /// Marks the page's values as `age` old, with new ones on the way.
    pub fn from_before(mut self, age: std::time::Duration) -> Page {
        self.note = Some(format!("Values from {}. Reading again...", ago(age)));
        self
    }
}

/// "under a minute ago", "3 minutes ago": the largest whole unit.
fn ago(age: std::time::Duration) -> String {
    let minutes = age.as_secs() / 60;
    let (n, unit) = match minutes {
        0 => return "under a minute ago".into(),
        1..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// A group of facts under a heading; the view can fold it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Section {
    pub title: String,
    /// A category whose icon the heading shows (Summary's blocks), by its id.
    pub icon: Option<String>,
    /// The heading's own item (a network adapter), by its [`icon`] key: drawn in place of
    /// [`Section::icon`].
    pub item_icon: Option<String>,
    /// Folded until the user opens it.
    pub closed: bool,
    /// What the view remembers its folding by, when sections come and go while the page is
    /// open; else its place on the page.
    pub key: Option<String>,
    pub items: Vec<Item>,
}

/// One fact or group of facts in a section.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Row(Row),
    Chips(Chips),
    Table(Table),
}

/// A label and its value.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// The value is not a fact but why there is none ("not available without a driver"): drawn
    /// dimmed.
    pub missing: bool,
    /// A short plain-language explanation of the label, shown on hover.
    pub hint: Option<String>,
    /// The category this row opens when its label is clicked (Summary), by its id.
    pub link: Option<String>,
    /// Identifies this PC or its owner (a serial number, an address): masked in copies when the
    /// user hides identifying details.
    pub private: bool,
    /// The item's own icon, as Windows shows it (#87): an [`icon`] key the app turns into a
    /// picture. Never part of a copy.
    pub icon: Option<String>,
    /// A share to show as a bar beside the value (0 to 1): memory in use, space used, load.
    pub bar: Option<f32>,
    /// What a private value reads when hidden, when not just "[hidden]": a list's count ("3
    /// [hidden]"), which says how many without naming any.
    pub masked_as: Option<String>,
    /// Values over the last minute, oldest first, to show as a small graph beside the value:
    /// each a share of the highest (0 to 1).
    pub trend: Vec<f32>,
}

/// Keys for an item's own icon, read from Windows at run time: a device by its instance id
/// (`device:`), a device class by its GUID (`class:`, the icon Device Manager shows for that
/// class), or a drive letter by its kind of drive (`volume:fixed:C:\`).
pub mod icon {
    /// Display adapters.
    pub const DISPLAY: &str = "class:4d36e968-e325-11ce-bfc1-08002be10318";
    /// Disk drives.
    pub const DISK: &str = "class:4d36e967-e325-11ce-bfc1-08002be10318";
    /// Optical drives.
    pub const CDROM: &str = "class:4d36e965-e325-11ce-bfc1-08002be10318";
    /// Processors.
    pub const PROCESSOR: &str = "class:50127dc3-0f36-415e-a6cc-4cb3be910b65";
    /// Network adapters.
    pub const NET: &str = "class:4d36e972-e325-11ce-bfc1-08002be10318";
    /// Memory devices: memory modules, which Windows lists no device for.
    pub const MEMORY: &str = "class:5099944a-f6b9-4057-a056-8c550228544c";
    /// Sound, video and game controllers.
    pub const MEDIA: &str = "class:4d36e96c-e325-11ce-bfc1-08002be10318";
    /// Storage controllers (SCSI, SATA in AHCI or RAID mode, SAS, NVMe).
    pub const STORAGE: &str = "class:4d36e97b-e325-11ce-bfc1-08002be10318";
    /// IDE ATA/ATAPI controllers.
    pub const IDE: &str = "class:4d36e96a-e325-11ce-bfc1-08002be10318";
    /// Bluetooth.
    pub const BLUETOOTH: &str = "class:e0cbf06c-cd8b-4647-bb8a-263b43f0f974";
    /// SD host controllers (eMMC).
    pub const SD_HOST: &str = "class:a0a588a4-c46f-4b37-b7ea-c82fe89870c6";
    /// System devices: whatever else is built into the board.
    pub const SYSTEM: &str = "class:4d36e97d-e325-11ce-bfc1-08002be10318";

    /// One device, by its instance id ("SCSI\Disk&Ven_...").
    pub fn device(instance: &str) -> String {
        format!("device:{instance}")
    }

    /// A security program by its program file (an antivirus' `pathToSignedProductExe`): the
    /// program's own icon, or the shell's shield when there is no file to read it from.
    pub fn security_program(exe: Option<&str>) -> String {
        format!("security:{}", exe.unwrap_or(""))
    }

    /// A drive letter ("C:") on a kind of drive.
    pub fn volume(letter: &str, kind: crate::live::DriveKind) -> String {
        format!("volume:{}:{letter}\\", kind.name())
    }
}

/// Short facts shown as chips after a label (instruction sets, features).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Chips {
    pub label: String,
    pub hint: Option<String>,
    pub chips: Vec<Chip>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Chip {
    pub text: String,
    /// What the chip's state is: a plain fact, or a feature that is on or off.
    pub state: ChipState,
    pub hint: Option<String>,
    /// Identifies this PC or its owner (a network's name): masked in copies when the user hides
    /// identifying details, like a private [`Row`].
    pub private: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ChipState {
    #[default]
    Plain,
    On,
    Off,
}

/// Rows of cells under column headings (one row per core, per module...).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Table {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
    /// Cells that identify this PC or its owner, as (row in `rows`, column): masked in copies
    /// when the user hides identifying details, like a private [`Row`]. A whole column of them
    /// is marked on the [`Column`] instead.
    pub private: Vec<(usize, usize)>,
    /// Each row's own icon (#87), by its index in `rows`: an [`icon`] key drawn before the
    /// row's first cell (a PCI device's, a memory module's). Never part of a copy.
    pub icons: Vec<Option<String>>,
    /// Who gave the table's facts ("this PC's firmware", "Windows"): named when a cell says a
    /// fact is missing ([`Table::missing`]).
    pub source: Option<String>,
    /// Cells' numbers, by row (of `rows`) then column: what a sort orders them by (bytes for a
    /// size, the number for a count), where their text alone would order "2 MB" after "10 KB".
    /// `None` (or a short list) for a cell that has none.
    pub keys: Vec<Vec<Option<f64>>>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Column {
    pub title: String,
    pub hint: Option<String>,
    /// Numbers line up on the right.
    pub right: bool,
    /// Every cell under it identifies this PC or its owner (a module's serial number, an
    /// address): masked in copies when the user hides identifying details. Never the heading.
    pub private: bool,
    /// It takes the room a table has left over in its card (else its widest text column does).
    pub fill: bool,
}

/// What a row says when the fact needs a kernel driver, which Mister Cleaner doesn't install.
pub const NEEDS_DRIVER: &str = "not available without a driver";

/// Who gave a table read from the firmware's own tables (SMBIOS), for [`Table::source`].
pub const FIRMWARE: &str = "this PC's firmware";

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row {
            label: label.into(),
            value: value.into(),
            ..Row::default()
        }
    }

    /// A row whose value says why the fact isn't there.
    pub fn missing(label: impl Into<String>, why: impl Into<String>) -> Row {
        Row {
            missing: true,
            ..Row::new(label, why)
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Row {
        self.hint = Some(hint.into());
        self
    }

    pub fn link(mut self, page: impl Into<String>) -> Row {
        self.link = Some(page.into());
        self
    }

    pub fn private(mut self) -> Row {
        self.private = true;
        self
    }

    /// Private, reading `masked` when hidden instead of "[hidden]".
    pub fn private_as(mut self, masked: impl Into<String>) -> Row {
        self.private = true;
        self.masked_as = Some(masked.into());
        self
    }

    /// What its value reads when identifying details are hidden.
    pub fn hidden_value(&self) -> String {
        self.masked_as
            .clone()
            .unwrap_or_else(|| crate::copy::HIDDEN.to_string())
    }

    pub fn bar(mut self, share: f32) -> Row {
        self.bar = Some(share.clamp(0.0, 1.0));
        self
    }

    pub fn trend(mut self, shares: Vec<f32>) -> Row {
        self.trend = shares;
        self
    }

    pub fn icon(mut self, key: impl Into<String>) -> Row {
        self.icon = Some(key.into());
        self
    }
}

impl Chip {
    pub fn plain(text: impl Into<String>) -> Chip {
        Chip {
            text: text.into(),
            ..Chip::default()
        }
    }

    pub fn on_off(text: impl Into<String>, on: bool) -> Chip {
        Chip {
            text: text.into(),
            state: if on { ChipState::On } else { ChipState::Off },
            ..Chip::default()
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Chip {
        self.hint = Some(hint.into());
        self
    }

    pub fn private(mut self) -> Chip {
        self.private = true;
        self
    }

    /// The chip as copied: its text, with "(off)" after a feature that is off.
    pub fn copy_text(&self) -> String {
        match self.state {
            ChipState::Off => format!("{} (off)", self.text),
            _ => self.text.clone(),
        }
    }
}

impl Column {
    pub fn new(title: impl Into<String>) -> Column {
        Column {
            title: title.into(),
            ..Column::default()
        }
    }

    pub fn right(mut self) -> Column {
        self.right = true;
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Column {
        self.hint = Some(hint.into());
        self
    }

    pub fn private(mut self) -> Column {
        self.private = true;
        self
    }

    /// The column takes the table's leftover width.
    pub fn fill(mut self) -> Column {
        self.fill = true;
        self
    }
}

impl Table {
    pub fn new(columns: Vec<Column>, rows: Vec<Vec<String>>) -> Table {
        Table {
            columns,
            rows,
            ..Table::default()
        }
    }

    /// Marks the cell in row `r` (of `rows`) and column `c` as identifying.
    pub fn private_cell(mut self, r: usize, c: usize) -> Table {
        self.private.push((r, c));
        self
    }

    /// Gives each row its own icon, by its index in `rows` (none past the list's end).
    pub fn icons(mut self, icons: Vec<Option<String>>) -> Table {
        self.icons = icons;
        self
    }

    /// Row `r`'s own icon key (of `rows`), if it has one.
    pub fn icon(&self, r: usize) -> Option<&str> {
        self.icons.get(r).and_then(|i| i.as_deref())
    }

    /// Whether the cell in row `r` (of `rows`) and column `c` identifies this PC or its owner.
    pub fn is_private(&self, r: usize, c: usize) -> bool {
        self.columns.get(c).is_some_and(|col| col.private) || self.private.contains(&(r, c))
    }

    /// Gives column `c` its cells' numbers, by row (of `rows`): see [`Table::keys`].
    pub fn column_keys(mut self, c: usize, keys: impl IntoIterator<Item = Option<f64>>) -> Table {
        for (r, k) in keys.into_iter().enumerate() {
            if self.keys.len() <= r {
                self.keys.resize(r + 1, Vec::new());
            }
            let row = &mut self.keys[r];
            if row.len() <= c {
                row.resize(c + 1, None);
            }
            row[c] = k;
        }
        self
    }

    /// The number the cell in row `r` (of `rows`) and column `c` sorts by, if it has one.
    pub fn sort_key(&self, r: usize, c: usize) -> Option<f64> {
        self.keys
            .get(r)
            .and_then(|row| row.get(c))
            .copied()
            .flatten()
    }

    /// Whether column `c` shows numbers: any of its cells has one to sort by.
    pub fn is_numeric(&self, c: usize) -> bool {
        (0..self.keys.len()).any(|r| self.sort_key(r, c).is_some())
    }

    /// The table with its rows as `order` gives them (each row's place in `rows`, every row
    /// once), each with its icon, its private cells and its numbers.
    pub fn reordered(&self, order: &[usize]) -> Table {
        let row = |r: usize| self.rows.get(r).cloned().unwrap_or_default();
        Table {
            columns: self.columns.clone(),
            rows: order.iter().map(|&r| row(r)).collect(),
            private: order
                .iter()
                .enumerate()
                .flat_map(|(place, &r)| {
                    let cells = self.private.iter().filter(move |(own, _)| *own == r);
                    cells.map(move |&(_, c)| (place, c))
                })
                .collect(),
            icons: order
                .iter()
                .map(|&r| self.icons.get(r).cloned().flatten())
                .collect(),
            source: self.source.clone(),
            keys: order
                .iter()
                .map(|&r| self.keys.get(r).cloned().unwrap_or_default())
                .collect(),
        }
    }

    /// Names who gave the table's facts, for the reason a missing cell gives.
    pub fn source(mut self, source: impl Into<String>) -> Table {
        self.source = Some(source.into());
        self
    }

    /// Why the cell in row `r` (of `rows`) and column `c` has no fact, when its words say it
    /// has none ("not reported", "none", "unknown", nothing at all): a sentence for its
    /// explanation. `None` for a cell with a fact, or past the table's end.
    pub fn missing(&self, r: usize, c: usize) -> Option<String> {
        let text = self.rows.get(r)?.get(c)?.trim();
        let from = self.source.as_deref().unwrap_or("Windows or the firmware");
        let lower = text.to_lowercase();
        Some(match lower.as_str() {
            "" => "Nothing to show here.".to_string(),
            "not reported" => format!("Not reported by {from}."),
            "none" => format!("None: {from} lists nothing here."),
            "unknown" => format!("Unknown: {from} gives a value with no known meaning."),
            "?" | "-" | "\u{2014}" | "n/a" => "Not known.".to_string(),
            t if t.starts_with("not ") => {
                let mut c = text.chars();
                let first = c.next().map(|f| f.to_uppercase().collect::<String>());
                format!("{}{}.", first.unwrap_or_default(), c.as_str())
            }
            _ => return None,
        })
    }
}

impl Section {
    pub fn new(title: impl Into<String>) -> Section {
        Section {
            title: title.into(),
            ..Section::default()
        }
    }

    /// Folded until the user opens it.
    pub fn closed(mut self) -> Section {
        self.closed = true;
        self
    }

    /// Remembered by `key`, wherever it is on the page.
    pub fn key(mut self, key: impl Into<String>) -> Section {
        self.key = Some(key.into());
        self
    }

    /// The heading's own item's icon.
    pub fn item_icon(mut self, key: impl Into<String>) -> Section {
        self.item_icon = Some(key.into());
        self
    }

    pub fn row(mut self, row: Row) -> Section {
        self.items.push(Item::Row(row));
        self
    }

    pub fn chips(mut self, label: impl Into<String>, chips: Vec<Chip>) -> Section {
        self.items.push(Item::Chips(Chips {
            label: label.into(),
            hint: None,
            chips,
        }));
        self
    }

    pub fn table(mut self, table: Table) -> Section {
        self.items.push(Item::Table(table));
        self
    }

    /// Gives the last chip list a hint (an explanation of its label).
    pub fn chips_hint(mut self, hint: impl Into<String>) -> Section {
        if let Some(Item::Chips(c)) = self.items.last_mut() {
            c.hint = Some(hint.into());
        }
        self
    }
}
