//! Options > Exclude: files, folders, kinds of files and registry entries that no clean touches.

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_lists::paths::Wrong;
use mcl_lists::{Entry, Exclusion, List};

use super::lists::{State, Undo, remove};
use super::parts::{self, H, Line, Lines};
use crate::appicons::{Known, Stock};
use crate::pages::heading;
use crate::pages::table::Col;

const COLS: [Col; 3] = [
    Col {
        icon: true,
        ..Col::new("What", 130.0)
    },
    Col {
        fill: true,
        ..Col::new("Where", 700.0)
    },
    Col::new("Which files", 160.0),
];

/// The kinds of entries, as the form offers them.
const WHAT: [(&str, f32); 4] = [
    ("File", 80.0),
    ("Folder", 80.0),
    ("Kinds of files", 120.0),
    ("Registry", 90.0),
];

#[derive(Default)]
pub struct Page {
    rows: Lines,
    /// The list the rows were made from.
    shown: Option<List<Exclusion>>,
    what: usize,
    first: String,
    second: String,
    /// What became of the last entry typed.
    said: String,
    undo: Option<Undo<Exclusion>>,
}

fn line(entry: &Entry<Exclusion>) -> Line {
    let Entry::Known(e) = entry else {
        return unknown(entry, "Nothing is analyzed while this entry is here");
    };
    let stock = match e {
        Exclusion::File(_) => Stock::Document,
        Exclusion::Folder(_) => Stock::Folder,
        Exclusion::Kinds { .. } => Stock::Document,
        Exclusion::Key { .. } => Stock::Settings,
    };
    Line {
        key: format!("{e:?}"),
        cells: vec![e.what().to_owned(), e.names(), e.which()],
        icon: Known {
            name: e.what().to_owned(),
            stock: Some(stock),
            ..Known::default()
        },
        ..Line::default()
    }
}

/// The row of an entry this version can't read: it stays, and can be removed.
pub fn unknown<T: std::fmt::Debug>(entry: &Entry<T>, note: &str) -> Line {
    let text = match entry {
        Entry::Unknown(value) | Entry::NoList(value) => value.to_string(),
        Entry::Known(_) => String::new(),
    };
    Line {
        key: text.clone(),
        cells: vec![
            "Can't be read".to_owned(),
            text.chars().take(300).collect(),
            String::new(),
        ],
        icon: Known {
            name: "Can't be read".to_owned(),
            stock: Some(Stock::Warning),
            ..Known::default()
        },
        note: Some(note.to_owned()),
        ..Line::default()
    }
}

impl Page {
    /// The entry in the form.
    fn typed(&self) -> Result<Exclusion, Wrong> {
        match self.what {
            0 => Exclusion::file(&self.first),
            1 => Exclusion::folder(&self.first),
            2 => Exclusion::kinds(&self.first, &self.second),
            _ => Exclusion::key(&self.first, &self.second),
        }
    }

    /// Adds the entry in the form to `list`; true when it is new.
    fn add(&mut self, list: &mut List<Exclusion>) -> bool {
        match self.typed() {
            Err(why) => self.said = why.says().to_owned(),
            Ok(entry) => {
                self.said = format!("Added: {}", entry.names());
                if let Exclusion::Kinds { kinds, .. } = &entry
                    && let Some(hint) = mcl_lists::paths::hint(kinds)
                {
                    self.said = format!("{}. {hint}", self.said);
                }
                match list.add(entry) {
                    Ok(()) => {
                        self.first.clear();
                        self.second.clear();
                        return true;
                    }
                    Err(why) => self.said = why.to_owned(),
                }
            }
        }
        false
    }
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State) {
    heading(
        ui,
        r,
        "Exclude",
        "No clean touches what is on this list, whatever is ticked in Custom Clean.",
    );
    let list = &mut st.saved.lists.exclude;
    let page = &mut st.exclude;
    if page.shown.as_ref() != Some(&*list) {
        page.rows.set(list.0.iter().map(line).collect());
        page.shown = Some(list.clone());
    }
    let id = Id::unique("options-exclude");
    let right = r.right() - 16.0;
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 64.0),
        pos2(right - 112.0, r.bottom() - 172.0),
    );
    let message = "Nothing is excluded.";
    let key = page.rows.show(ui, id, frame, "Exclusions", &COLS, message);
    let at = pos2(right - 96.0, frame.top());
    let selected = page.rows.selected();
    let mut changed = remove(ui, at, list, &selected, key, &mut page.undo);

    // The form.
    let top = frame.bottom() + 12.0;
    let at = pos2(r.left() + 16.0, top);
    if let Some(n) = parts::choices(ui, id.with("what"), at, "Exclude", &WHAT, page.what) {
        page.what = n;
        page.said.clear();
    }
    let (name, hint) = match page.what {
        0 => ("The file's path", r"C:\Folder\file.txt"),
        1 => ("The folder's path", r"C:\Folder"),
        2 => ("In this folder", "Every drive"),
        _ => ("The key", r"HKEY_CURRENT_USER\Software\Name"),
    };
    let two = match page.what {
        2 => Some(("The kinds of files", "*.pst; *.ost")),
        3 => Some(("One value of it", "The whole key")),
        _ => None,
    };
    let y = top + 36.0;
    let width = right - 112.0 - (r.left() + 16.0);
    let first_w = if two.is_some() { width - 228.0 } else { width };
    let first = Rect::from_min_size(pos2(r.left() + 16.0, y), vec2(first_w, H));
    let mut enter = parts::field(ui, id.with("first"), first, &mut page.first, name, hint);
    if let Some((name, hint)) = two {
        let second = Rect::from_min_size(pos2(first.right() + 8.0, y), vec2(220.0, H));
        enter |= parts::field(ui, id.with("second"), second, &mut page.second, name, hint);
    }
    let add = Rect::from_min_size(pos2(right - 96.0, y), vec2(96.0, H));
    if parts::push(ui, add, "Add", true, None) || enter {
        changed |= page.add(list);
    }
    let at = pos2(r.left() + 16.0, y + 36.0);
    if !page.said.is_empty() {
        parts::lines(ui, id.with("said"), at, width, &page.said, false);
    } else if list.has_unknown() {
        let said = mcl_lists::UNREAD_EXCLUSION;
        parts::lines(ui, id.with("said"), at, width, said, false);
    } else {
        let said = "A folder is excluded with everything in it, and a key with everything below it. \
                    What isn't there yet can be excluded too.";
        parts::lines(ui, id.with("said"), at, width, said, true);
    }
    if changed {
        st.lists_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_entry_is_added_once_and_a_wrong_one_says_why() {
        let (mut page, mut list) = (Page::default(), List::default());
        page.first = "folder".into();
        assert!(!page.add(&mut list));
        assert_eq!(page.said, Wrong::NotFull.says());
        assert_eq!(page.first, "folder", "what was typed stays, to put right");
        page.first = "\"D:/Work/plan.txt\"".into();
        assert!(page.add(&mut list));
        assert_eq!(page.said, r"Added: D:\Work\plan.txt");
        page.first = r"d:\Work\plan.txt".into();
        assert!(!page.add(&mut list));
        assert_eq!(list.0.len(), 1);
        page.what = 2;
        (page.first, page.second) = (String::new(), "*.pst".into());
        assert!(page.add(&mut list));
        assert_eq!(
            line(&list.0[1]).cells,
            ["Kinds of files", "Every drive", "*.pst"]
        );
        assert_eq!(page.said, "Added: Every drive");
        page.second = "docx".into();
        assert!(page.add(&mut list));
        assert!(page.said.contains("*.docx"), "{}", page.said);
    }
}
