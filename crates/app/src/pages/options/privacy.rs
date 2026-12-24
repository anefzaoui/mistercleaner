//! Options > Privacy: the crash reports Mister Cleaner keeps on this computer, how many and how much
//! room they take, and a button that deletes them (#271). mcl-crash's `tidy` says which are never
//! removed; the list of those shown already is crashui.rs's.
//!
//! The folder is read when the page opens, on a thread of its own, and again after a deletion.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_crash::tidy::{self, DAYS, Gone, Kept, MOST, ROOM};

use crate::pages::custom::size_text;
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::heading;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets::{button, fill_px};

/// How the reading of the folder stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stands {
    /// This run keeps no reports, or may not change the list of those shown.
    #[default]
    None,
    Reading,
    Read(Kept),
    /// The log says why.
    Failed,
}

/// What a thread of the page brings.
struct News {
    kept: Result<Kept, ()>,
    /// After a deletion: what went.
    gone: Option<Result<Gone, ()>>,
}

/// The page's state.
#[derive(Default)]
pub struct State {
    /// The crashes folder, in a run that may change it.
    folder: Option<PathBuf>,
    stands: Stands,
    work: Option<Receiver<News>>,
    /// The pass the page was last drawn in: it was opened when that isn't the last one.
    drawn: Option<u64>,
    /// The question is open: how far its words are scrolled.
    asking: Option<f32>,
    /// What the last deletion came to.
    said: Option<String>,
}

impl State {
    /// The crashes folder this run keeps its reports in. Without one (tests too) nothing is read.
    pub fn keep_in(&mut self, crashes: PathBuf) {
        self.folder = Some(crashes);
    }

    /// Reads the folder on a thread of its own, after deleting what was shown when `delete`.
    fn start(&mut self, ctx: &egui::Context, delete: bool) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if !matches!(self.stands, Stands::Read(_)) {
            self.stands = Stands::Reading;
        }
        let (tell, told) = channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("crash reports kept".into())
            .spawn(move || {
                let _ = tell.send(work(&folder, delete));
                ctx.request_repaint();
            });
        if let Err(e) = started {
            tracing::warn!("crash reports: no thread to look at them ({e})");
        }
        // Without a thread its sender is gone, which `hear` takes for a failure.
        self.work = Some(told);
    }

    fn hear(&mut self) {
        let Some(work) = &self.work else { return };
        let news = match work.try_recv() {
            Ok(news) => news,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => News {
                kept: Err(()),
                gone: None,
            },
        };
        self.work = None;
        self.stands = news.kept.map_or(Stands::Failed, Stands::Read);
        if let Some(gone) = news.gone {
            self.said = Some(came_to(gone));
        }
    }
}

/// What the thread does: `delete` first, when asked for, then the count.
fn work(folder: &Path, delete: bool) -> News {
    let seen = crate::crashui::offered(folder);
    let failed = |e: std::io::Error| tracing::warn!("crash reports: the folder can't be used: {e}");
    let gone = delete.then(|| tidy::empty(folder, &seen, crate::win32::DUMP_FILE).map_err(failed));
    let kept = tidy::kept(folder, &seen).map_err(failed);
    News { kept, gone }
}

/// "1 report", "4 reports".
fn reports(n: usize) -> String {
    match n {
        1 => "1 report".to_owned(),
        n => format!("{n} reports"),
    }
}

/// What a deletion came to.
fn came_to(gone: Result<Gone, ()>) -> String {
    let Ok(gone) = gone else {
        return "Nothing was deleted: the folder can't be used. The log says why.".to_owned();
    };
    let mut said = format!(
        "{} deleted ({}).",
        reports(gone.reports),
        size_text(gone.bytes)
    );
    if gone.failed > 0 {
        said.push_str(&format!(
            " {} couldn't be deleted: another program may have it open.",
            reports(gone.failed)
        ));
    }
    said
}

/// What the page says of those that weren't shown yet.
fn waiting(unseen: usize) -> Option<String> {
    match unseen {
        0 => None,
        1 => Some(
            "1 report wasn't shown yet: it stays until a start of Mister Cleaner shows it."
                .to_owned(),
        ),
        n => Some(format!(
            "{n} reports weren't shown yet: they stay, and each start of Mister Cleaner shows one."
        )),
    }
}

/// What the page says of those with a file that couldn't be read.
fn couldnt_read(unread: usize) -> Option<String> {
    (unread > 0).then(|| {
        format!(
            "{} couldn't be read: another program may have it open. The log says more.",
            reports(unread)
        )
    })
}

/// The button's own word, for the tests and a screen reader.
const DELETE: &str = "Delete reports...";

/// The page's lines: below the heading, a row every 18 px.
const LEFT: f32 = 16.0;
const TOP: f32 = 72.0;
const LINE: f32 = 18.0;
const BAR: (f32, f32) = (240.0, 8.0);

/// Draws the page.
pub fn privacy(ui: &mut Ui, r: Rect, title: &str, st: &mut State) {
    let pass = ui.ctx().cumulative_pass_nr();
    let opened = st.drawn.replace(pass).is_none_or(|last| pass > last + 1);
    if opened {
        st.asking = None;
        st.said = None;
        if !demo(st) && st.work.is_none() {
            st.start(ui.ctx(), false);
        }
    }
    st.hear();
    heading(
        ui,
        r,
        title,
        "What Mister Cleaner keeps on this computer about its own crashes. The other settings come with their features.",
    );
    let t = theme::get();
    let line = |y: f32, s: &str, style, color| {
        let at = pos2(r.min.x + LEFT, r.min.y + y);
        text::draw(ui, at, s, style, color, t.content_bg);
    };
    line(TOP, "Crash reports", UI_BOLD, t.text);
    let kept = match st.stands {
        Stands::Read(kept) => kept,
        _ => Kept::default(),
    };
    let now = match st.stands {
        Stands::None => "This run of Mister Cleaner can't look after its crash reports.".to_owned(),
        Stands::Reading => "Counting them...".to_owned(),
        Stands::Failed => "Their folder can't be read. The log says why.".to_owned(),
        Stands::Read(Kept {
            reports: 0,
            unread: 0,
            ..
        }) => "None is kept.".to_owned(),
        Stands::Read(Kept { reports: 0, .. }) => "None could be read.".to_owned(),
        Stands::Read(kept) => format!("{}, {}", reports(kept.reports), size_text(kept.bytes)),
    };
    line(TOP + 20.0, &now, UI, t.text);
    let mut y = TOP + 20.0 + LINE;
    if kept.reports > 0 {
        let bar = Rect::from_min_size(r.min + vec2(LEFT, y + 4.0), vec2(BAR.0, BAR.1));
        let share = (kept.bytes as f32 / ROOM as f32).min(1.0);
        fill_px(ui, bar, t.track);
        let full = vec2((bar.width() * share).ceil(), bar.height());
        fill_px(ui, Rect::from_min_size(bar.min, full), t.accent);
        let of = format!("of {} at most", size_text(ROOM));
        let at = pos2(bar.max.x + 8.0, r.min.y + y);
        text::draw(ui, at, &of, UI, t.text_dim, t.content_bg);
        y += LINE;
    }
    y += 8.0;
    let rules = [
        "They stay on this computer: nothing is sent unless you send it.".to_owned(),
        "A report can have a snapshot of Mister Cleaner's memory beside it, which can hold private data."
            .to_owned(),
        format!(
            "Once shown to you, a report is removed when it is {DAYS} days old, or when {MOST} newer ones or {} of them are kept.",
            size_text(ROOM)
        ),
    ];
    let more = waiting(kept.unseen)
        .into_iter()
        .chain(couldnt_read(kept.unread));
    for s in rules.into_iter().chain(more) {
        line(y, &s, UI, t.text_dim);
        y += LINE;
    }
    y += 10.0;
    let shown = kept.reports - kept.unseen.min(kept.reports);
    let on = shown > 0 && st.work.is_none();
    let at = Rect::from_min_size(r.min + vec2(LEFT, y), vec2(150.0, 28.0));
    if button(ui, at, DELETE, false, on).clicked() && on {
        st.asking = Some(0.0);
        st.said = None;
    }
    if let Some(said) = &st.said {
        let at = pos2(at.max.x + 12.0, at.min.y + 8.0);
        text::draw(ui, at, said, UI, t.text, t.content_bg);
    }
    ask(ui, shown, kept.unseen, st);
}

/// The question before anything is deleted, while it is open.
fn ask(ui: &Ui, shown: usize, unseen: usize, st: &mut State) {
    let Some(scroll) = &mut st.asking else { return };
    let what = match shown {
        1 => "The report and the snapshot of memory beside it are".to_owned(),
        n => format!("The {n} reports and the snapshots of memory beside them are"),
    };
    let mut words = vec![
        format!("{what} deleted from this computer for good. This can't be undone."),
        "A report helps to find what went wrong. If you want to send one, do it first.".to_owned(),
    ];
    words.extend(waiting(unseen));
    let does = format!("Delete {}", reports(shown));
    let d = Dialog {
        id: Id::unique("delete-crash-reports"),
        title: &format!("{does}?"),
        description: &words.join("\n"),
        button: &does,
        on: true,
    };
    match dialog::show(ui, &d, scroll, &mut Plain(&words)) {
        Some(Pressed::Do) => {
            st.asking = None;
            st.start(ui.ctx(), true);
        }
        Some(Pressed::Cancel) => st.asking = None,
        None => {}
    }
}

/// A made-up state for pictures (`MCL_REPORTS_DEMO=some`, `unseen`, `unread`, `none`, `reading`, `failed`, `off`,
/// `deleted` or `ask`; debug and `dev` builds). Nothing is read then, and nothing deleted.
fn demo(st: &mut State) -> bool {
    if !(cfg!(debug_assertions) || cfg!(feature = "dev")) {
        return false;
    }
    let Ok(asked) = std::env::var("MCL_REPORTS_DEMO") else {
        return false;
    };
    set_demo(st, &asked)
}

fn set_demo(st: &mut State, asked: &str) -> bool {
    let some = Kept {
        reports: 4,
        bytes: 13_000_000,
        unseen: 0,
        unread: 0,
    };
    st.stands = match asked {
        "some" | "ask" => Stands::Read(some),
        "unseen" => Stands::Read(Kept { unseen: 1, ..some }),
        "unread" => Stands::Read(Kept {
            unread: 1,
            ..Kept::default()
        }),
        "none" | "deleted" => Stands::Read(Kept::default()),
        "reading" => Stands::Reading,
        "failed" => Stands::Failed,
        "off" => Stands::None,
        _ => return false,
    };
    st.folder = None;
    st.asking = (asked == "ask").then_some(0.0);
    st.said = (asked == "deleted").then(|| {
        came_to(Ok(Gone {
            reports: 4,
            bytes: 13_000_000,
            failed: 0,
        }))
    });
    true
}

#[cfg(all(test, windows))]
mod tests;
