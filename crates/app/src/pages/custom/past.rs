//! The earlier cleans, in Custom Clean's panel (#19): what each one took, what can still be done
//! with it, and the question before kept files are deleted for good, or put back over something.
//! That can't be undone, so it is asked every time and never remembered.

use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, pos2, vec2};

use super::clean::{self, Act, Shown, number, say};
use super::lines;
use crate::cleaning::clean::{CutFile, Failed, Held, Past, Whose, words};
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::dialog::{self, Dialog, LINE, Plain, Pressed, UNDER, paragraph};
use crate::pages::table::{self, Col, Rows};
use crate::text::{self, Style, UI};
use crate::theme;

/// What is asked about before it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Doing {
    /// The kept files of these cleans.
    DeleteForGood(Vec<u64>),
    /// These files, over what is in their place.
    PutBackAnyway(Vec<CutFile>),
}

/// Each paragraph in lines, and what they were broken for: the width, the scale, [`Confirm::all`].
type Broken = ((f32, f32, bool), Vec<Vec<String>>);

/// So many files are named before "and 2 more".
const NAMED: usize = 5;

/// The question before kept files are deleted for good, or put back over something.
pub(super) struct Confirm {
    pub doing: Doing,
    of: Whose,
    title: String,
    button: String,
    says: Vec<String>,
    /// The files that are replaced; `all`: each is named.
    names: Vec<String>,
    all: bool,
    scroll: f32,
    /// A long list of files in lines, kept from pass to pass.
    broken: Option<Broken>,
}

impl Confirm {
    fn new(doing: Doing, (title, button): (String, String), says: Vec<String>) -> Confirm {
        Confirm {
            doing,
            of: Whose::Cleans,
            title,
            button,
            says,
            names: Vec::new(),
            all: false,
            scroll: 0.0,
            broken: None,
        }
    }

    /// For these of the earlier cleans or fixes; none if they keep nothing.
    pub fn delete(of: Whose, past: &[Past], cleans: &[u64]) -> Option<Confirm> {
        let held: Vec<&Past> = past
            .iter()
            .filter(|p| cleans.contains(&p.clean) && words::held(p).any())
            .collect();
        let all = sum(held.iter().copied());
        all.any().then(|| Confirm {
            of,
            ..Confirm::new(
                Doing::DeleteForGood(held.iter().map(|p| p.clean).collect()),
                of.delete_question(all, held.len()),
                words::deleting_says(all),
            )
        })
    }

    /// For the files that an earlier undo was cut off in.
    pub fn anyway(files: Vec<CutFile>) -> Confirm {
        let names = files.iter().map(|f| f.path.clone()).collect();
        let (ask, says) = (words::anyway_question(&files), words::anyway(&files));
        Confirm {
            names,
            ..Confirm::new(Doing::PutBackAnyway(files), ask, says)
        }
    }

    /// The same question of the list as it is now; none if there is nothing left to ask.
    pub fn renewed(self, past: &[Past]) -> Option<Confirm> {
        match &self.doing {
            Doing::DeleteForGood(cleans) => {
                let new = Confirm::delete(self.of, past, cleans)?;
                Some(if new.title == self.title && new.says == self.says {
                    self
                } else {
                    new
                })
            }
            Doing::PutBackAnyway(files) => {
                let held = |f: &CutFile| {
                    past.iter()
                        .any(|p| p.clean == f.clean && words::held(p).any())
                };
                files.iter().all(held).then_some(self)
            }
        }
    }

    /// How many files aren't named.
    fn more(&self) -> usize {
        if self.all {
            0
        } else {
            self.names.len().saturating_sub(NAMED)
        }
    }

    fn paragraphs(&self) -> Vec<&String> {
        let named = self.names.len() - self.more();
        self.says.iter().chain(&self.names[..named]).collect()
    }

    fn break_lines(&mut self, ui: &Ui, width: f32) {
        let key = (width, ui.ctx().pixels_per_point(), self.all);
        if self.broken.as_ref().is_none_or(|(k, _)| *k != key) {
            let fits = |s: &str| text::width(ui, s, UI) <= width;
            let all = self.paragraphs();
            let all = all.into_iter().map(|p| lines(p, fits)).collect();
            self.broken = Some((key, all));
        }
    }

    fn more_id() -> Id {
        Id::unique("past-question-more")
    }
}

/// With more files than are named at first; else [`Plain`] words do.
impl dialog::Words for Confirm {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        self.break_lines(ui, width);
        let (_, all) = self.broken.as_ref().expect("just broken");
        let words: f32 = all.iter().map(|p| p.len() as f32 * LINE + UNDER).sum();
        words + if self.more() > 0 { LINE + UNDER } else { 0.0 }
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        self.break_lines(ui, at.width());
        let t = theme::get();
        let clip = ui.clip_rect();
        let mut y = at.min.y;
        let (_, all) = self.broken.as_ref().expect("just broken");
        for (n, (whole, broken)) in self.paragraphs().into_iter().zip(all).enumerate() {
            let size = vec2(at.width(), broken.len() as f32 * LINE);
            let place = Rect::from_min_size(pos2(at.min.x, y), size);
            paragraph(ui, ui.scope_id().with(("said", n)), place, whole);
            for line in broken {
                if y + LINE >= clip.min.y && y <= clip.max.y {
                    text::draw(ui, pos2(at.min.x, y), line, UI, t.text, t.content_bg);
                }
                y += LINE;
            }
            y += UNDER;
        }
        let more = self.more();
        if more == 0 {
            return None;
        }
        // All of them, one press away.
        let label = format!("and {more} more");
        let size = vec2(text::width(ui, &label, UI).ceil() + 2.0, LINE);
        let place = Rect::from_min_size(pos2(at.min.x, y), size);
        let resp = ui.interact(place, Confirm::more_id(), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &label));
        let style = Style {
            underline: true,
            ..UI
        };
        text::draw(ui, place.min, &label, style, t.group_text, t.content_bg);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let focused = resp.has_focus();
        if focused && crate::list::keyboard_in_use(ui.ctx()) {
            crate::list::focus_mark(ui, place.expand(1.0), t.text);
        }
        if resp.clicked() {
            self.all = true;
            ui.ctx().request_repaint();
        }
        focused.then_some(place)
    }
}

/// Asks it over the whole window: whether it is to be done, once answered. The keys start
/// on the box, so Enter does nothing by itself.
pub(super) fn confirm(ui: &Ui, c: &mut Confirm) -> Option<bool> {
    let said: Vec<String> = c.paragraphs().into_iter().cloned().collect();
    let mut description = said.clone();
    if c.more() > 0 {
        description.push(format!("and {} more", c.more()));
    }
    let (title, button, mut scroll) = (c.title.clone(), c.button.clone(), c.scroll);
    let d = Dialog {
        id: Id::unique(("past-question", matches!(c.doing, Doing::DeleteForGood(_)))),
        title: &title,
        description: &description.join("\n"),
        button: &button,
        on: true,
    };
    let pressed = if c.names.len() > NAMED {
        dialog::show(ui, &d, &mut scroll, c)
    } else {
        dialog::show(ui, &d, &mut scroll, &mut Plain(&said))
    };
    c.scroll = scroll;
    pressed.map(|p| p == Pressed::Do)
}

const COLS: [Col; 5] = [
    Col::new("Date", 170.0),
    number("Files"),
    number("Size"),
    number("Registry"),
    Col {
        fill: true,
        ..Col::new("State", 400.0)
    },
];

/// Fixes hold registry entries only.
const FIX_COLS: [Col; 3] = [COLS[0], number("Entries"), COLS[4]];

struct PastRows<'a>(&'a [Past], Whose);

impl PastRows<'_> {
    /// Row `id` is the clean's own number.
    fn get(&self, id: usize) -> Option<&Past> {
        self.0.iter().find(|p| p.clean as usize == id)
    }

    /// Column `col` as [`COLS`] has it.
    fn col(&self, col: usize) -> usize {
        match self.1 {
            Whose::Cleans => col,
            Whose::Fixes => [0, 3, 4][col],
        }
    }
}

impl Rows for PastRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(p) = self.get(id) else {
            return String::new();
        };
        match self.col(col) {
            0 => words::moment(p.at),
            1 => super::count_text(p.files),
            2 => super::size_text(p.bytes),
            3 => super::count_text(p.registry),
            _ => words::state(p.state),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(p) = self.get(id) else {
            return SortKey::Missing;
        };
        match self.col(col) {
            0 => {
                let (m, d) = (p.at, p.at.day);
                let days = (u64::from(m.year) * 12 + u64::from(d.month)) * 31 + u64::from(d.day);
                let minutes = (days * 24 + u64::from(m.hour)) * 60 + u64::from(m.minute);
                SortKey::Num(minutes as f64)
            }
            1 => SortKey::Num(p.files as f64),
            2 => SortKey::Num(p.bytes as f64),
            3 => SortKey::Num(p.registry as f64),
            _ => SortKey::text(&words::state(p.state)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(p) = self.get(id) else {
            return String::new();
        };
        let state = words::state(p.state);
        let all = words::amount(p.files, p.registry);
        if p.files == 0 {
            return format!("{}, {all}, {state}", words::moment(p.at));
        }
        format!("{}, {all}, {}, {state}", self.cell(id, 0), self.cell(id, 2))
    }

    /// Nothing can be done with it any more.
    fn dim(&self, id: usize) -> bool {
        self.get(id).is_none_or(|p| !p.state.held())
    }
}

/// What these still keep, together.
fn sum<'a>(past: impl Iterator<Item = &'a Past>) -> Held {
    past.map(words::held).fold(Held::default(), Held::and)
}

/// What is known of the earlier cleans. Only a true list takes orders.
pub(super) enum Listed<'a> {
    True(&'a [Past]),
    /// A new one is asked for.
    Old(&'a [Past]),
    /// It couldn't be read.
    Unread(&'a Failed),
}

/// The earlier cleans, under what the last undo or deletion did (`said`), with what can be done
/// with the selected ones, all of them together. `deletes`: deleting for good is one of it.
pub(super) fn list(
    ui: &mut Ui,
    p: Place,
    said: &[String],
    cut: &[CutFile],
    listed: &Listed,
    (of, deletes): (Whose, bool),
    st: &mut table::State,
) -> Option<Act> {
    let (past, fresh): (&[Past], bool) = match listed {
        Listed::True(all) => (all, true),
        Listed::Old(all) => (all, false),
        Listed::Unread(_) => (&[], false),
    };
    let mut n = say(ui, p, 0, said.first().map_or(of.title(), |s| s), true);
    for line in said.iter().skip(1) {
        n = say(ui, p, n, line, false);
    }
    // Only cleans that still keep something can be undone or deleted.
    let held = |ids: &[usize]| -> Vec<u64> {
        let of = |id: &usize| past.iter().find(|p| p.clean as usize == *id);
        let held = ids.iter().filter_map(of).filter(|p| p.state.held());
        held.map(|p| p.clean).filter(|_| fresh).collect()
    };
    let ids: Vec<usize> = past.iter().map(|p| p.clean as usize).collect();
    let picked = held(&st.list.sel.ids_in(&ids));
    let kept = sum(past.iter().filter(|p| picked.contains(&p.clean)));
    let note = if let Listed::Unread(why) = listed {
        of.list_unread(why)
    } else if !fresh {
        of.reading().into()
    } else if kept.any() && deletes {
        words::deleting_frees(kept)
    } else if kept.any() {
        words::still_kept(kept)
    } else if sum(past.iter()).any() {
        of.select(deletes).into()
    } else {
        of.nothing(deletes).into()
    };
    n = say(ui, p, n, &note, false);
    let some = |act: Act| (!picked.is_empty()).then_some(act);
    let mut buttons = vec![
        ("Back", Some(Act::Back)),
        ("Undo", some(Act::Undo(picked.clone()))),
    ];
    if deletes {
        let act = some(Act::AskDelete(picked.clone()));
        buttons.push(("Delete for good now", act));
    }
    if !cut.is_empty() {
        let act = Act::AskAnyway(cut.to_vec());
        buttons.push(("Put back anyway", fresh.then_some(act)));
    }
    let act = clean::under(ui, p, n, &buttons);
    let mut menu = vec![of.show(), Command::Undo];
    menu.extend(deletes.then_some(Command::DeleteForGood));
    menu.push(Command::Copy);
    let shown = Shown {
        n,
        buttons: true,
        id: match of {
            Whose::Cleans => "past-cleans",
            Whose::Fixes => "past-fixes",
        },
        label: of.title(),
        cols: match of {
            Whose::Cleans => &COLS,
            Whose::Fixes => &FIX_COLS,
        },
        ids: &ids,
        message: (fresh && ids.is_empty()).then_some(of.none_yet()),
        menu: &menu,
    };
    let rows = PastRows(past, of);
    let out = clean::table(ui, p, &shown, &rows, st);
    let files = |id: usize| Act::Files(id as u64, rows.cell(id, 0));
    let asked = match out.command {
        Some((Command::ShowFiles | Command::ShowEntries, ids)) => ids.first().map(|id| files(*id)),
        Some((Command::Undo, ids)) => Some(held(&ids)).filter(|h| !h.is_empty()).map(Act::Undo),
        Some((Command::DeleteForGood, ids)) => Some(held(&ids))
            .filter(|h| !h.is_empty())
            .map(Act::AskDelete),
        _ => out.open.map(files),
    };
    act.or(asked)
}
