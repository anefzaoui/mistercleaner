//! The earlier cleans, in Custom Clean's panel (#19): what each one took, what can still be done
//! with it, and the question before kept files are deleted for good, or put back over something.
//! That can't be undone, so it is asked every time and never remembered.

use egui::{Id, Rect, Ui, pos2, vec2};

use super::clean::{self, Act, Shown, number, say};
use super::lines;
use crate::cleaning::clean::{CutFile, Failed, Held, Of, Past, PastState, words};
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::dialog::{self, Dialog, LINE, Plain, Pressed, UNDER, paragraph};
use crate::pages::table::{self, Col, Rows};
use crate::text::{self, UI};
use crate::theme;

/// What is asked about before it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Doing {
    /// The kept files of these cleans.
    DeleteForGood(Vec<u64>),
    /// These files, over what is in their place.
    PutBackAnyway(Vec<CutFile>),
    /// These cleans, the newest first, with programs that have to be closed for it and that nobody can
    /// see.
    Undo(Vec<u64>),
}

/// Each paragraph in lines, and what they were broken for: the width and the scale.
type Broken = ((f32, f32), Vec<Vec<String>>);

/// The question before kept files are deleted for good, or put back over something, or under a program
/// that nobody can see running.
pub(super) struct Confirm {
    pub doing: Doing,
    title: String,
    button: String,
    says: Vec<String>,
    /// The files that are replaced: each is named, however many.
    names: Vec<String>,
    scroll: f32,
    /// A long list of files in lines, kept from pass to pass.
    broken: Option<Broken>,
}

impl Confirm {
    fn new(doing: Doing, (title, button): (String, String), says: Vec<String>) -> Confirm {
        Confirm {
            doing,
            title,
            button,
            says,
            names: Vec::new(),
            scroll: 0.0,
            broken: None,
        }
    }

    /// For these of the earlier cleans; none if they keep nothing.
    pub fn delete(past: &[Past], cleans: &[u64]) -> Option<Confirm> {
        let held: Vec<&Past> = past
            .iter()
            .filter(|p| cleans.contains(&p.clean) && p.state.deletable())
            .collect();
        let all = sum(held.iter().copied(), words::deletable);
        all.takes_room().then(|| {
            Confirm::new(
                Doing::DeleteForGood(held.iter().map(|p| p.clean).collect()),
                words::delete_question(all, held.len()),
                // Which ones: the list is dimmed under the question, or scrolled away.
                held.iter()
                    .map(|p| words::which(p))
                    .chain(words::deleting_says(all))
                    .collect(),
            )
        })
    }

    /// Before an undo of these; none when every program of theirs can be seen, as then nothing has to be
    /// asked.
    pub fn undo(past: &[Past], cleans: &[u64]) -> Option<Confirm> {
        let of = |clean: &u64| past.iter().find(|p| p.clean == *clean);
        let held: Vec<&Past> = cleans.iter().filter_map(of).collect();
        let held: Vec<&Past> = held.into_iter().filter(|p| p.state.held()).collect();
        let mut unseen: Vec<String> = Vec::new();
        for name in held.iter().flat_map(|p| &p.unseen) {
            if !unseen.contains(name) {
                unseen.push(name.clone());
            }
        }
        // The box scrolls, and they are what it is about: all of them.
        let (close, _) = words::close_first(&unseen, true)?;
        let which = held.iter().map(|p| words::which(p));
        Some(Confirm::new(
            Doing::Undo(held.iter().map(|p| p.clean).collect()),
            words::undo_question(held.len()),
            which.chain([close]).collect(),
        ))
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
        let new = match &self.doing {
            Doing::DeleteForGood(cleans) => Confirm::delete(past, cleans)?,
            Doing::Undo(cleans) => Confirm::undo(past, cleans)?,
            Doing::PutBackAnyway(files) => {
                let held = |f: &CutFile| {
                    past.iter()
                        .any(|p| p.clean == f.clean && words::held(p).any())
                };
                return files.iter().all(held).then_some(self);
            }
        };
        Some(if new.title == self.title && new.says == self.says {
            self
        } else {
            new
        })
    }

    fn paragraphs(&self) -> impl Iterator<Item = &String> {
        self.says.iter().chain(&self.names)
    }

    fn break_lines(&mut self, ui: &Ui, width: f32) {
        let key = (width, ui.ctx().pixels_per_point());
        if self.broken.as_ref().is_none_or(|(k, _)| *k != key) {
            let fits = |s: &str| text::width(ui, s, UI) <= width;
            let all = self.paragraphs().map(|p| lines(p, fits)).collect();
            self.broken = Some((key, all));
        }
    }
}

/// With names of files, of which there can be many; else [`Plain`] words do.
impl dialog::Words for Confirm {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        self.break_lines(ui, width);
        let (_, all) = self.broken.as_ref().expect("just broken");
        all.iter().map(|p| p.len() as f32 * LINE + UNDER).sum()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        self.break_lines(ui, at.width());
        let t = theme::get();
        let clip = ui.clip_rect();
        let mut y = at.min.y;
        let (_, all) = self.broken.as_ref().expect("just broken");
        for (n, (whole, broken)) in self.paragraphs().zip(all).enumerate() {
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
        None
    }
}

/// Asks it over the whole window: whether it is to be done, once answered. The keys start
/// on the box, so Enter does nothing by itself.
pub(super) fn confirm(ui: &Ui, c: &mut Confirm) -> Option<bool> {
    let said: Vec<String> = c.paragraphs().cloned().collect();
    let (title, button, mut scroll) = (c.title.clone(), c.button.clone(), c.scroll);
    let d = Dialog {
        id: Id::unique(("past-question", matches!(c.doing, Doing::DeleteForGood(_)))),
        title: &title,
        description: &said.join("\n"),
        button: &button,
        on: true,
    };
    let pressed = if c.names.is_empty() {
        dialog::show(ui, &d, &mut scroll, &mut Plain(&said))
    } else {
        dialog::show(ui, &d, &mut scroll, c)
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
            3 => super::count_text(p.registry),
            _ => words::state_of(p),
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
            3 => SortKey::Num(p.registry as f64),
            _ => SortKey::text(&words::state_of(p)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(p) = self.get(id) else {
            return String::new();
        };
        let c = |col| self.cell(id, col);
        let all = words::all_of(Held {
            files: p.files,
            registry: p.registry,
            folders: p.folders,
            ..Held::default()
        });
        if p.files == 0 {
            return format!("{}, {all}, {}", c(0), c(4));
        }
        format!("{}, {all}, {}, {}", c(0), c(2), c(4))
    }

    /// Nothing can be done with it any more.
    fn dim(&self, id: usize) -> bool {
        self.get(id).is_none_or(|p| !p.state.deletable())
    }
}

/// While the list is asked for.
pub(super) const READING: &str = "Reading the list of cleans...";

/// What these have together of what `of` tells of each.
fn sum<'a>(past: impl Iterator<Item = &'a Past>, of: fn(&Past) -> Held) -> Held {
    past.map(of).fold(Held::default(), Held::and)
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
    deletes: bool,
    st: &mut table::State,
) -> Option<Act> {
    let (past, fresh): (&[Past], bool) = match listed {
        Listed::True(all) => (all, true),
        Listed::Old(all) => (all, false),
        Listed::Unread(_) => (&[], false),
    };
    let mut n = say(ui, p, 0, said.first().map_or("Past cleans", |s| s), true);
    for line in said.iter().skip(1) {
        n = say(ui, p, n, line, false);
    }
    // Only cleans that still keep something can be undone. What a deletion failed at can only be
    // deleted.
    let able = |ids: &[usize], can: fn(PastState) -> bool| -> Vec<u64> {
        let of = |id: &usize| past.iter().find(|p| p.clean as usize == *id);
        let able = ids.iter().filter_map(of).filter(|p| can(p.state));
        able.map(|p| p.clean).filter(|_| fresh).collect()
    };
    let held = |ids: &[usize]| able(ids, PastState::held);
    let deletable = |ids: &[usize]| able(ids, PastState::deletable);
    let ids: Vec<usize> = past.iter().map(|p| p.clean as usize).collect();
    let selected = st.list.sel.ids_in(&ids);
    let (picked, doomed) = (held(&selected), deletable(&selected));
    let of = |some: &[u64], what| sum(past.iter().filter(|p| some.contains(&p.clean)), what);
    let kept = of(&picked, words::held);
    let (all, stuck) = (of(&doomed, words::deletable), of(&doomed, words::stuck));
    let any = |p: &Past| p.state.held() || (deletes && p.state.deletable());
    let note = if let Listed::Unread(why) = listed {
        words::list_unread(why)
    } else if !fresh {
        READING.into()
    } else if all.any() && deletes {
        let mut note = words::deleting_frees(all);
        if stuck.any() {
            note = format!("{note} {}", words::only_deletable(stuck));
        }
        note
    } else if kept.any() {
        words::still_kept(kept)
    } else if past.iter().any(any) {
        if deletes {
            "Select a clean to undo it or to delete its files for good.".into()
        } else {
            "Select a clean to undo it.".into()
        }
    } else if deletes {
        "No clean has anything that can be put back or deleted.".into()
    } else {
        "No clean has anything that can be put back.".into()
    };
    n = say(ui, p, n, &note, false);
    let mut buttons = vec![
        ("Back", Some(Act::Back)),
        (
            "Undo",
            (!picked.is_empty()).then(|| Act::Undo(picked.clone())),
        ),
    ];
    if !cut.is_empty() {
        let act = Act::AskAnyway(cut.to_vec());
        buttons.push(("Put back anyway", fresh.then_some(act)));
    }
    // The last, and away from those that give something back.
    if deletes {
        let act = (!doomed.is_empty()).then(|| Act::AskDelete(doomed.clone()));
        buttons.push((clean::DELETE, act));
    }
    let act = clean::under(ui, p, n, &buttons);
    let mut menu = vec![Command::ShowFiles, Command::Undo];
    menu.extend(deletes.then_some(Command::DeleteForGood));
    menu.push(Command::Copy);
    let shown = Shown {
        n,
        buttons: true,
        id: "past-cleans",
        label: "Past cleans",
        cols: &COLS,
        ids: &ids,
        message: (fresh && ids.is_empty()).then_some("Nothing is kept of an earlier clean."),
        menu: &menu,
    };
    let rows = PastRows(past);
    let out = clean::table(ui, p, &shown, &rows, st);
    let files = |id: usize| Act::Files(Of::Clean(id as u64), rows.cell(id, 0));
    let asked = match out.command {
        Some((Command::ShowFiles, ids)) => ids.first().map(|id| files(*id)),
        Some((Command::Undo, ids)) => Some(held(&ids)).filter(|h| !h.is_empty()).map(Act::Undo),
        Some((Command::DeleteForGood, ids)) => Some(deletable(&ids))
            .filter(|h| !h.is_empty())
            .map(Act::AskDelete),
        _ => out.open.map(files),
    };
    act.or(asked)
}
