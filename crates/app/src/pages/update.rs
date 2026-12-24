//! The window of a newer version (#17): which one, what is new, and the way to it. A box over the
//! window (dialog.rs), in each state of selfupdate.rs: what is new with "Update now", the download
//! with its bar, "Restart and update", and why it stopped. Our own design: the reference shows a web
//! page there.

use egui::accesskit::Role;
use egui::{Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};

use super::dialog::{self, Dialog, LINE, Pressed, UNDER, Words};
use crate::selfupdate::{Open, Step, Updater, progress};
use crate::text::{self, LINK, UI, UI_BOLD};
use crate::theme;
use crate::widgets::fill_px;
use mcl_update::notes::Line;

/// What the person asked of it.
pub enum Asked {
    /// The button.
    GoOn,
    Cancel,
    /// Nobody asked: the setup is at work, and waits for the app to close.
    Close,
    /// The release's page, at this address.
    Page(String),
}

const PAGE_LINK: &str = "Open the release page";
/// The download's bar, and the gap under it.
const BAR: f32 = 12.0;
const POINT: f32 = 12.0;

/// The release page's address: ours, for a version this program read as one. The address a server
/// names for it is never opened.
fn page_of(version: &str) -> String {
    match mcl_version::Version::parse(version) {
        Ok(v) => {
            mcl_update::github::release_page(mcl_update::github::WEB, mcl_update::REPO, &v.tag())
        }
        Err(_) => mcl_update::github::latest_page(mcl_update::github::WEB, mcl_update::REPO),
    }
}

/// Draws the window, if one is open.
pub fn show(ui: &Ui, updater: &mut Updater) -> Option<Asked> {
    let close = updater.poll();
    let open = updater.open.as_mut()?;
    let (button, on) = match &open.step {
        Step::Offer => ("Update now", open.cannot.is_none()),
        Step::Loading(_) => ("Update now", false),
        Step::Ready(_) => ("Restart and update", true),
        Step::Starting(_) | Step::Closing => ("Restart and update", false),
        Step::Failed(_) => ("Try again", open.cannot.is_none()),
    };
    if matches!(open.step, Step::Loading(_) | Step::Starting(_)) {
        // The share of it that has arrived grows without an event of its own, and a setup sends none.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(200));
    }
    let mut words = body(open);
    let title = format!("Mister Cleaner {}", open.release.version);
    let description = words.said();
    let dialog = Dialog {
        id: Id::unique("mcl-update-window"),
        title: &title,
        description: &description,
        button,
        on,
    };
    let mut scroll = open.scroll;
    let pressed = dialog::show(ui, &dialog, &mut scroll, &mut words);
    let clicked = words.clicked;
    let page = clicked.then(|| Asked::Page(page_of(&open.release.version)));
    open.scroll = scroll;
    if close {
        return Some(Asked::Close);
    }
    page.or(pressed.map(|p| match p {
        Pressed::Do => Asked::GoOn,
        Pressed::Cancel => Asked::Cancel,
    }))
}

/// A piece of what the window says, one under the other.
enum Piece {
    /// A sentence; `live`: a screen reader says it when it changes.
    Say {
        text: String,
        live: bool,
    },
    Dim(String),
    Heading(String),
    Point(String),
    /// The download's bar: how much of it is there, once that is known.
    Bar(Option<f32>),
    Link,
}

struct Body {
    pieces: Vec<Piece>,
    /// The link was clicked.
    clicked: bool,
}

fn body(open: &Open) -> Body {
    let say = |text: &str| Piece::Say {
        text: text.to_owned(),
        live: true,
    };
    let mut pieces = Vec::new();
    let current = mcl_version::VERSION;
    let date = match open.release.date.as_str() {
        "" => String::new(),
        date => format!(", published on {date}"),
    };
    pieces.push(Piece::Say {
        text: format!("A new version is available{date}. You have version {current}."),
        live: false,
    });
    match &open.step {
        Step::Offer => pieces.extend(open.cannot.map(say)),
        Step::Loading(job) => {
            let (text, share) = progress(job);
            pieces.push(Piece::Say { text, live: false });
            pieces.push(Piece::Bar(share));
        }
        Step::Ready(_) => pieces.push(say(
            "The update is downloaded and checked. Mister Cleaner closes, updates and starts again. \
             Your settings stay as they are.",
        )),
        Step::Starting(_) => pieces.push(say(
            "The setup starts. If Windows asks whether it may change this PC, choose Yes. Mister Cleaner \
             closes once the setup is at work.",
        )),
        Step::Closing => pieces.push(say("Mister Cleaner closes now, to be updated.")),
        Step::Failed(said) => {
            pieces.push(say(&said.what));
            if !said.todo.is_empty() {
                pieces.push(say(said.todo));
            }
        }
    }
    pieces.push(Piece::Link);
    pieces.push(Piece::Heading("What is new".to_owned()));
    if open.notes.is_empty() {
        pieces.push(Piece::Dim("The release page says it.".to_owned()));
    }
    pieces.extend(open.notes.iter().map(|line| match line {
        Line::Heading(s) => Piece::Heading(s.clone()),
        Line::Point(s) => Piece::Point(s.clone()),
        Line::Text(s) => Piece::Say {
            text: s.clone(),
            live: false,
        },
    }));
    Body {
        pieces,
        clicked: false,
    }
}

impl Body {
    /// All its words, for a screen reader.
    fn said(&self) -> String {
        let words = self.pieces.iter().filter_map(|p| match p {
            Piece::Say { text, .. } | Piece::Dim(text) | Piece::Heading(text) => {
                Some(text.as_str())
            }
            Piece::Point(text) => Some(text),
            Piece::Bar(_) | Piece::Link => None,
        });
        words.collect::<Vec<_>>().join("\n")
    }
}

/// A piece's lines, `width` wide, with their style and what they are indented by.
fn broken(ui: &Ui, piece: &Piece, width: f32) -> (Vec<String>, text::Style, f32) {
    let (s, style, indent) = match piece {
        Piece::Say { text, .. } | Piece::Dim(text) => (text, UI, 0.0),
        Piece::Heading(text) => (text, UI_BOLD, 0.0),
        Piece::Point(text) => (text, UI, POINT),
        Piece::Bar(_) | Piece::Link => return (Vec::new(), UI, 0.0),
    };
    let fits = |s: &str| text::width(ui, s, style) <= width - indent;
    (super::custom::lines(s, fits), style, indent)
}

/// The gap under a piece.
fn under(piece: &Piece) -> f32 {
    match piece {
        Piece::Point(_) | Piece::Heading(_) => 3.0,
        _ => UNDER,
    }
}

impl Words for Body {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let of = |p: &Piece| match p {
            Piece::Bar(_) => BAR,
            Piece::Link => LINE,
            _ => broken(ui, p, width).0.len() as f32 * LINE,
        };
        self.pieces.iter().map(|p| of(p) + under(p)).sum()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let mut y = at.min.y;
        let mut keys = None;
        for (n, piece) in self.pieces.iter().enumerate() {
            let id = ui.scope_id().with(("update", n));
            match piece {
                Piece::Bar(share) => {
                    let bar = Rect::from_min_size(pos2(at.min.x, y), vec2(at.width(), BAR));
                    fill_px(ui, bar, t.border);
                    let inside = bar.shrink(1.0);
                    fill_px(ui, inside, t.progress_track);
                    let share = share.unwrap_or(0.0).clamp(0.0, 1.0);
                    let done = vec2((inside.width() * share).round(), inside.height());
                    fill_px(ui, Rect::from_min_size(inside.min, done), t.progress);
                    let resp = ui.interact(bar, id, Sense::hover());
                    resp.widget_info(|| {
                        WidgetInfo::labeled(Role::ProgressIndicator, true, "Download")
                    });
                    ui.ctx().accesskit_node_builder(id, |node| {
                        node.set_min_numeric_value(0.0);
                        node.set_max_numeric_value(100.0);
                        node.set_numeric_value(f64::from((share * 100.0).round()));
                    });
                    y += BAR;
                }
                Piece::Link => {
                    let size = vec2(text::width(ui, PAGE_LINK, UI), LINE);
                    let place = Rect::from_min_size(pos2(at.min.x, y), size);
                    let link = ui.interact(place, link_id(), Sense::click());
                    link.widget_info(|| WidgetInfo::labeled(Role::Link, true, PAGE_LINK));
                    let colour = if link.hovered() { t.link_hover } else { t.link };
                    if link.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    text::draw(ui, place.min, PAGE_LINK, LINK, colour, t.content_bg);
                    if link.has_focus() {
                        keys = Some(place);
                        if crate::list::keyboard_in_use(ui.ctx()) {
                            crate::list::focus_mark(ui, place.expand(2.0), t.link);
                        }
                    }
                    self.clicked |= link.clicked();
                    y += LINE;
                }
                Piece::Say { .. } | Piece::Dim(_) | Piece::Heading(_) | Piece::Point(_) => {
                    let (lines, style, indent) = broken(ui, piece, at.width());
                    let size = vec2(at.width(), lines.len() as f32 * LINE);
                    let place = Rect::from_min_size(pos2(at.min.x, y), size);
                    let colour = match piece {
                        Piece::Dim(_) => t.text_dim,
                        _ => t.text,
                    };
                    dialog::paragraph(ui, id, place, &lines.join(" "));
                    if let Piece::Say { live: true, .. } = piece {
                        ui.ctx().accesskit_node_builder(id, |node| {
                            node.set_live(egui::accesskit::Live::Polite);
                        });
                    }
                    if matches!(piece, Piece::Point(_)) {
                        let dot =
                            Rect::from_min_size(pos2(at.min.x + 3.0, y + 5.0), vec2(3.0, 3.0));
                        fill_px(ui, dot, colour);
                    }
                    for line in lines {
                        let from = pos2(at.min.x + indent, y);
                        text::draw(ui, from, &line, style, colour, t.content_bg);
                        y += LINE;
                    }
                }
            }
            y += under(piece);
        }
        keys
    }
}

/// The link's own id.
pub fn link_id() -> Id {
    Id::unique("mcl-update-page-link")
}

/// Development only (debug and `dev` builds): `MCL_UPDATE_WINDOW` opens the window in a state for a
/// screenshot, as test copies are never given real mouse or keyboard input: `offer`, `off` (this
/// copy as it is), `loading`, `ready`, `starting`, `closing`, `failed`. Nothing is asked or downloaded, and its
/// buttons do nothing real.
pub fn demo() -> Updater {
    let mut updater = Updater::default();
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return updater;
    }
    let Ok(state) = std::env::var("MCL_UPDATE_WINDOW") else {
        return updater;
    };
    show_state(&mut updater, &state);
    updater
}

/// The window with the made-up release, in `state`.
fn show_state(updater: &mut Updater, state: &str) {
    use mcl_update::Error;
    use mcl_update::job::{Job, Ready};
    let release = crate::bottom_bar::example();
    if state == "off" {
        updater.show(release);
        return;
    }
    let step = match state {
        "offer" => Step::Offer,
        "loading" => Step::Loading(Job::standing(12_900_000, 31_000_000)),
        "ready" => Step::Ready(Ready::Files),
        "starting" => Step::Starting(crate::selfupdate::finish::Setup::standing(false, || false)),
        "closing" => Step::Closing,
        "failed" => Step::Failed(mcl_update::say::said(&Error::BadChecksum)),
        _ => return,
    };
    updater.show_as(release, None);
    if let Some(open) = &mut updater.open {
        open.step = step;
    }
}

// The words are drawn by Windows (text.rs).
#[cfg(all(test, windows))]
mod tests;
