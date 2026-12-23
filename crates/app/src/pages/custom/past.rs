//! The earlier cleans, in Custom Clean's panel (#19): what each one took, what can still be done
//! with it, and the question before kept files are deleted for good. That can't be undone, so it
//! is asked every time and never remembered.

use egui::{Id, Ui};

use super::clean::{self, Act, Cut, Shown, number, say};
use crate::cleaning::clean::{Of, Past, words};
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::table::{self, Col, Rows};

/// What is asked about before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Doing {
    DeleteForGood,
    /// Over what is in its place.
    PutBackAnyway,
}

/// The question before kept files are deleted for good, or put back over something.
pub(super) struct Confirm {
    pub doing: Doing,
    pub cleans: Vec<u64>,
    files: u64,
    says: [String; 2],
    scroll: f32,
}

impl Confirm {
    /// For these of the earlier cleans; none if they keep no file.
    pub fn of(past: &[Past], cleans: &[u64]) -> Option<Confirm> {
        let held: Vec<&Past> = past
            .iter()
            .filter(|p| cleans.contains(&p.clean) && words::held(p).0 > 0)
            .collect();
        let files = held.iter().map(|p| words::held(p).0).sum();
        let bytes = held.iter().map(|p| words::held(p).1).sum();
        (files > 0).then(|| Confirm {
            doing: Doing::DeleteForGood,
            cleans: held.iter().map(|p| p.clean).collect(),
            files,
            says: [words::frees(bytes), words::NO_WAY_BACK.into()],
            scroll: 0.0,
        })
    }

    /// For the `files` of these cleans that an earlier undo left half done.
    pub fn anyway(cleans: Vec<u64>, files: u64) -> Confirm {
        Confirm {
            doing: Doing::PutBackAnyway,
            cleans,
            files,
            says: words::ANYWAY.map(String::from),
            scroll: 0.0,
        }
    }
}

/// Asks it over the whole window: whether it is to be done, once answered. The keys start
/// on the box, so Enter does nothing by itself.
pub(super) fn confirm(ui: &Ui, c: &mut Confirm) -> Option<bool> {
    let (title, button) = match c.doing {
        Doing::DeleteForGood => words::delete_question(c.files),
        Doing::PutBackAnyway => words::anyway_question(c.files),
    };
    let d = Dialog {
        id: Id::unique(("past-question", c.doing == Doing::DeleteForGood)),
        title: &title,
        description: &c.says.join("\n"),
        button: &button,
        on: true,
    };
    let pressed = dialog::show(ui, &d, &mut c.scroll, &mut Plain(&c.says));
    pressed.map(|p| p == Pressed::Do)
}

const COLS: [Col; 4] = [
    Col::new("Date", 170.0),
    number("Files"),
    number("Size"),
    Col {
        fill: true,
        ..Col::new("State", 400.0)
    },
];

struct PastRows<'a>(&'a [Past]);

impl PastRows<'_> {
    /// Row `id` is the clean's own number.
    fn get(&self, id: usize) -> Option<&Past> {
        self.0.iter().find(|p| p.clean as usize == id)
    }
}

impl Rows for PastRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(p) = self.get(id) else {
            return String::new();
        };
        match col {
            0 => words::moment(p.at),
            1 => super::count_text(p.files),
            2 => super::size_text(p.bytes),
            _ => words::state(p.state),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(p) = self.get(id) else {
            return SortKey::Missing;
        };
        match col {
            0 => {
                let (m, d) = (p.at, p.at.day);
                let days = (u64::from(m.year) * 12 + u64::from(d.month)) * 31 + u64::from(d.day);
                let minutes = (days * 24 + u64::from(m.hour)) * 60 + u64::from(m.minute);
                SortKey::Num(minutes as f64)
            }
            1 => SortKey::Num(p.files as f64),
            2 => SortKey::Num(p.bytes as f64),
            _ => SortKey::text(&words::state(p.state)),
        }
    }

    fn name(&self, id: usize) -> String {
        let c = |col| self.cell(id, col);
        format!("{}, {} files, {}, {}", c(0), c(1), c(2), c(3))
    }

    /// Nothing can be done with it any more.
    fn dim(&self, id: usize) -> bool {
        self.get(id).is_none_or(|p| !p.state.held())
    }
}

/// The earlier cleans, under what the last undo or deletion did (`said`), with what can be done
/// with the selected ones.
pub(super) fn list(
    ui: &mut Ui,
    p: Place,
    said: &[String],
    cut: &Option<Cut>,
    past: &[Past],
    st: &mut table::State,
) -> Option<Act> {
    let mut n = say(ui, p, 0, said.first().map_or("Past cleans", |s| s), true);
    for line in said.iter().skip(1) {
        n = say(ui, p, n, line, false);
    }
    // Only cleans that still keep files can be undone or deleted.
    let held = |ids: &[usize]| -> Vec<u64> {
        let of = |id: &usize| past.iter().find(|p| p.clean as usize == *id);
        let held = ids.iter().filter_map(of).filter(|p| p.state.held());
        held.map(|p| p.clean).collect()
    };
    let ids: Vec<usize> = past.iter().map(|p| p.clean as usize).collect();
    let picked = held(&st.list.sel.ids_in(&ids));
    let mut buttons = vec![("Back", Act::Back)];
    if let Some(c) = cut {
        buttons.push(("Put back anyway", Act::AskAnyway(c.clone())));
    }
    let bytes: u64 = past
        .iter()
        .filter(|p| picked.contains(&p.clean))
        .map(|p| words::held(p).1)
        .sum();
    let note = if picked.is_empty() {
        if past.iter().any(|p| p.state.held()) {
            "Select a clean to undo it or to delete its files for good.".into()
        } else {
            String::new()
        }
    } else {
        buttons.push(("Undo", Act::Undo(picked.clone())));
        buttons.push(("Delete for good now", Act::AskDelete(picked)));
        words::frees(bytes)
    };
    let act = clean::under(ui, p, n, &buttons, &note);
    let shown = Shown {
        n,
        buttons: true,
        id: "past-cleans",
        label: "Past cleans",
        cols: &COLS,
        ids: &ids,
        message: ids.is_empty().then_some("No cleans yet."),
        menu: &[
            Command::ShowFiles,
            Command::Undo,
            Command::DeleteForGood,
            Command::Copy,
        ],
    };
    let rows = PastRows(past);
    let out = clean::table(ui, p, &shown, &rows, st);
    let files = |id: usize| Act::Files(Of::Clean(id as u64), rows.cell(id, 0));
    let asked = match out.command {
        Some((Command::ShowFiles, ids)) => ids.first().map(|id| files(*id)),
        Some((Command::Undo, ids)) => Some(held(&ids)).filter(|h| !h.is_empty()).map(Act::Undo),
        Some((Command::DeleteForGood, ids)) => Some(held(&ids))
            .filter(|h| !h.is_empty())
            .map(Act::AskDelete),
        _ => out.open.map(files),
    };
    act.or(asked)
}
