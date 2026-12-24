//! Options > Include: the person's own files and folders to clean, by Custom Clean's "Custom Files and
//! Folders". Each is looked at on the disk when it is added and when the page opens, on a thread of its
//! own; what is refused says why, and is never cleaned.

use std::time::{Duration, Instant};

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_lists::include::Goes;
use mcl_lists::{Entry, Inclusion, List, Refused};

use super::demo;
use super::exclude::unknown;
use super::lists::{State, Undo, remove};
use super::parts::{self, H, Line, Lines};
use crate::appicons::{Known, Stock};
use crate::pages::heading;
use crate::pages::table::Col;
use crate::tools::reading::{News, Reading, Stands, THREADS};

const COLS: [Col; 3] = [
    Col {
        icon: true,
        ..Col::new("What", 300.0)
    },
    Col::new("What goes", 210.0),
    Col {
        fill: true,
        ..Col::new("State", 460.0)
    },
];

const WHAT: [(&str, f32); 2] = [("File", 80.0), ("Folder", 80.0)];

/// An entry, and why it isn't cleaned if it isn't.
type Judged = (Inclusion, Result<(), Refused>);

pub struct Page {
    rows: Lines,
    shown: Option<List<Inclusion>>,
    judged: Vec<Judged>,
    looking: Option<Reading<Vec<Judged>, ()>>,
    /// The entry in the form is being looked at.
    adding: Option<Reading<Vec<Judged>, ()>>,
    what: usize,
    path: String,
    kinds: String,
    subfolders: bool,
    itself: bool,
    said: String,
    undo: Option<Undo<Inclusion>>,
    seen: Option<u64>,
}

impl Default for Page {
    fn default() -> Page {
        Page {
            rows: Lines::default(),
            shown: None,
            judged: Vec::new(),
            looking: None,
            adding: None,
            what: 1,
            path: String::new(),
            kinds: String::new(),
            subfolders: true,
            itself: false,
            said: String::new(),
            undo: None,
            seen: None,
        }
    }
}

/// Each entry with its answer from the disk. A `new` one comes back as it goes on the list
/// ([`Inclusion::found`]).
fn judge(entries: Vec<Inclusion>, new: bool) -> Vec<Judged> {
    use crate::cleaning::person::{DISK, places};
    let places = places(&crate::cleaning::account::Account::current());
    entries
        .into_iter()
        .map(|e| match new {
            false => {
                let answer = e.judge(&places, &DISK);
                (e, answer)
            }
            true => match e.clone().found(&places, &DISK) {
                Ok(found) => (found, Ok(())),
                Err(why) => (e, Err(why)),
            },
        })
        .collect()
}

/// By the text alone, for a made-up picture and the tests: no disk is asked.
fn judge_made_up(entries: Vec<Inclusion>) -> Vec<Judged> {
    let places = demo::places();
    entries
        .into_iter()
        .map(|e| {
            let answer = places.judge(e.path());
            (e, answer)
        })
        .collect()
}

fn start(
    ctx: &egui::Context,
    entries: Vec<Inclusion>,
    new: bool,
    made_up: bool,
) -> Option<Reading<Vec<Judged>, ()>> {
    let ctx = ctx.clone();
    let work = move |tell: &dyn Fn(News<Vec<Judged>, ()>) -> bool| {
        tell(News::Rows(match made_up || cfg!(test) {
            true => judge_made_up(entries),
            false => judge(entries, new),
        }));
    };
    Reading::start(&THREADS, Instant::now(), work, move || {
        ctx.request_repaint();
    })
}

impl Page {
    /// The answer for `entry`: none while it isn't known.
    fn state(&self, entry: &Inclusion) -> Option<Result<(), Refused>> {
        let at = self.judged.iter().rev().find(|(e, _)| e.same_place(entry));
        at.map(|(_, answer)| *answer)
    }

    fn line(&self, entry: &Entry<Inclusion>) -> Line {
        let Entry::Known(e) = entry else {
            return unknown(entry, "Nothing is cleaned for this entry");
        };
        let (state, dim) = match self.state(e) {
            Some(Ok(())) => ("Goes with \"Custom Files and Folders\"", false),
            Some(Err(why)) => (why.says(), true),
            None if self.looking.is_some() => ("Being looked at…", false),
            None => (
                "Not known. It is looked at again before anything is cleaned.",
                true,
            ),
        };
        let stock = match e.goes {
            Goes::File(_) => Stock::Document,
            Goes::Folder(_) => Stock::Folder,
        };
        Line {
            key: format!("{e:?}"),
            cells: vec![e.path().to_owned(), e.what(), state.to_owned()],
            icon: Known {
                name: e.path().to_owned(),
                stock: Some(stock),
                ..Known::default()
            },
            dim,
            ..Line::default()
        }
    }

    /// Looks at the entries when the page opens or the list changed, and takes in the answers.
    fn update(&mut self, ui: &Ui, list: &mut List<Inclusion>, made_up: Option<&str>) -> bool {
        let frame = ui.ctx().cumulative_frame_nr();
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        self.seen = Some(frame);
        let mut fresh = false;
        if opened && self.looking.is_none() {
            let entries: Vec<Inclusion> = list.known().cloned().collect();
            if !entries.is_empty() {
                self.looking = start(ui.ctx(), entries, false, made_up.is_some());
                fresh = true;
            }
        }
        if let Some(reading) = &mut self.looking {
            let (news, stands) = reading.look(Instant::now());
            for n in news {
                if let News::Rows(judged) = n {
                    self.judged = judged;
                    fresh = true;
                }
            }
            if stands != Stands::Reading {
                self.looking = None;
                fresh = true;
            }
        }
        let mut changed = false;
        if let Some(reading) = &mut self.adding {
            let (news, stands) = reading.look(Instant::now());
            for n in news {
                if let News::Rows(judged) = n {
                    changed |= self.answered(judged, list);
                }
            }
            if stands != Stands::Reading {
                self.adding = None;
                if stands != Stands::Done {
                    self.said = "Windows didn't answer for this place, so it isn't added.".into();
                }
            }
        }
        if self.looking.is_some() || self.adding.is_some() {
            // The limit passes without news to wake the window.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        if fresh || self.shown.as_ref() != Some(&*list) {
            let lines = list.0.iter().map(|e| self.line(e)).collect();
            self.rows.set(lines);
            self.shown = Some(list.clone());
        }
        changed
    }

    /// The entry in the form was looked at: it is added when it may be cleaned.
    fn answered(&mut self, judged: Vec<Judged>, list: &mut List<Inclusion>) -> bool {
        let mut changed = false;
        for (entry, answer) in judged {
            match answer {
                Err(why) => self.said = why.says().to_owned(),
                Ok(()) => {
                    if let Err(why) = list.add(entry.clone()) {
                        self.said = why.to_owned();
                        continue;
                    }
                    self.said = format!("Added: {}", entry.path());
                    if let Goes::Folder(f) = &entry.goes
                        && let Some(hint) = mcl_lists::paths::hint(&f.kinds)
                    {
                        self.said = format!("{}. {hint}", self.said);
                    }
                    self.judged.push((entry, answer));
                    self.path.clear();
                    self.kinds.clear();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Looks at the entry in the form, unless its text already says that it can't be one.
    fn add(&mut self, ctx: &egui::Context, made_up: bool) {
        let typed = match self.what {
            0 => Inclusion::file(&self.path),
            _ => Inclusion::folder(&self.path, &self.kinds, self.subfolders, self.itself),
        };
        match typed {
            Err(why) => self.said = why.says().to_owned(),
            Ok(entry) => {
                self.said.clear();
                self.adding = start(ctx, vec![entry], true, made_up);
                if self.adding.is_none() {
                    self.said = "Windows didn't answer for this place, so it isn't added.".into();
                }
            }
        }
    }
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State, made_up: Option<&str>) {
    heading(
        ui,
        r,
        "Include",
        "Your own files and folders to clean. They go when \"Custom Files and Folders\" is ticked in \
         Custom Clean.",
    );
    let list = &mut st.saved.lists.include;
    let page = &mut st.include;
    let mut changed = page.update(ui, list, made_up);
    let id = Id::unique("options-include");
    let right = r.right() - 16.0;
    let left = r.left() + 16.0;
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 64.0),
        pos2(right - 112.0, r.bottom() - 200.0),
    );
    let message = "Nothing is included.";
    let key = page
        .rows
        .show(ui, id, frame, "Files and folders to clean", &COLS, message);
    let selected = page.rows.selected();
    let at = pos2(right - 96.0, frame.top());
    changed |= remove(ui, at, list, &selected, key, &mut page.undo);

    let top = frame.bottom() + 12.0;
    if let Some(n) = parts::choices(
        ui,
        id.with("what"),
        pos2(left, top),
        "Include",
        &WHAT,
        page.what,
    ) {
        page.what = n;
        page.said.clear();
    }
    let folder = page.what == 1;
    let y = top + 36.0;
    let width = right - 112.0 - left;
    let path_w = if folder { width - 228.0 } else { width };
    let (name, hint) = match folder {
        true => ("The folder's path", r"C:\Folder"),
        false => ("The file's path", r"C:\Folder\file.txt"),
    };
    let field = Rect::from_min_size(pos2(left, y), vec2(path_w, H));
    let mut enter = parts::field(ui, id.with("path"), field, &mut page.path, name, hint);
    if folder {
        let field = Rect::from_min_size(pos2(field.right() + 8.0, y), vec2(220.0, H));
        let kinds = &mut page.kinds;
        enter |= parts::field(
            ui,
            id.with("kinds"),
            field,
            kinds,
            "Only these kinds of files",
            "Every file, or *.tmp; *.log",
        );
    }
    let add = Rect::from_min_size(pos2(right - 96.0, y), vec2(96.0, H));
    let free = page.adding.is_none();
    let why = (!free).then_some("The place above is being looked at.");
    if (parts::push(ui, add, "Add", true, why) || enter) && free {
        page.add(ui.ctx(), made_up.is_some());
    }
    let mut y = y + 36.0;
    if folder {
        let at = pos2(left, y);
        let name = "Also in the folders in it";
        if parts::check(ui, id.with("sub"), at, name, page.subfolders, None) {
            page.subfolders = !page.subfolders;
        }
        // The folder can only go when all that is in it does.
        let can = page.subfolders && page.kinds.trim().is_empty();
        let why = (!can).then_some("It can only go when all that is in it does.");
        let name = "The folder itself too";
        let at = pos2(left + 240.0, y);
        if parts::check(ui, id.with("itself"), at, name, page.itself && can, why) {
            page.itself = !page.itself;
        }
        y += 26.0;
    }
    let at = pos2(left, y);
    if page.adding.is_some() {
        parts::lines(
            ui,
            id.with("said"),
            at,
            width,
            "Looking at this place…",
            true,
        );
    } else if !page.said.is_empty() {
        parts::lines(ui, id.with("said"), at, width, &page.said, false);
    } else {
        let said = "Windows' and programs' folders, your main folders as a whole, whole drives, links \
                    and places on other computers are refused. What is on Exclude stays.";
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
    fn only_a_place_that_may_be_cleaned_is_added() {
        let (mut page, mut list) = (Page::default(), List::default());
        let entry = |p: &str| Inclusion::folder(p, "", true, false).unwrap();
        let windows = judge_made_up(vec![entry(r"C:\Windows\Temp")]);
        assert!(!page.answered(windows, &mut list));
        assert_eq!(page.said, Refused::Windows.says());
        assert!(list.0.is_empty());
        let mine = judge_made_up(vec![entry(r"D:\Render cache")]);
        assert!(page.answered(mine.clone(), &mut list));
        assert!(!page.answered(mine, &mut list), "once");
        assert_eq!(list.0.len(), 1);
        let line = page.line(&list.0[0]);
        assert!(!line.dim && line.cells[2].starts_with("Goes with"));
        // One the settings brought, refused now.
        list.0.push(Entry::Known(entry(r"C:\Windows")));
        page.judged
            .extend(judge_made_up(vec![entry(r"C:\Windows")]));
        let line = page.line(&list.0[1]);
        assert!(line.dim);
        assert_eq!(line.cells[2], Refused::Windows.says());
    }
}
