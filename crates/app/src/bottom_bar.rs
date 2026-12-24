//! The bottom bar: the running version and "Check for updates", a link that starts the update
//! check (mcl-update's) on a thread of its own and says in the bar how it goes, on one line left
//! of the version (docs/spec/bottom-bar.md). Looking by itself as the app starts and once a day
//! ([`UpdateCheck::by_itself`]) is written and switched off ([`crate::abilities::LOOK_FOR_UPDATES`]);
//! it says something only when there is a newer version. The
//! window that shows one is selfupdate.rs's: nothing here downloads an update.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Event, Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2};
use mcl_update::{Found, Install, Net, Release, Sources};

use crate::metrics as m;
use crate::text::{self, LINK, UI};
use crate::theme::Theme;

/// The link's text and its name for screen readers.
const LINK_TEXT: &str = "Check for updates";

/// How long a check may take in all. Each connection and read has its own limit (mcl-update's),
/// but a server that sends a little now and then would stay under those for good.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// How an update check ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing newer is published (or nothing is published yet).
    NoNewer,
    /// This one is published, newer than the running one.
    Newer(Box<Release>),
    /// No answer: the log says why.
    Failed,
}

/// Starts one check; its outcome arrives on the channel. A channel closed without one is a check
/// that failed.
type Start = Box<dyn Fn(&egui::Context) -> Receiver<Outcome>>;

/// The update check behind the link: at most one runs at a time.
pub struct UpdateCheck {
    start: Start,
    /// The check now running.
    running: Option<Receiver<Outcome>>,
    /// The person asked for it: the bar says how it goes, and a newer version opens its window. Else
    /// it runs by itself, and only a newer version is said.
    asked: bool,
    /// How the last one ended.
    last: Option<Outcome>,
    /// When this run last looked, asked or not.
    looked: Option<Instant>,
    /// Whether it may look by itself at all ([`looks_by_itself`]).
    may_look: bool,
    /// The release whose window is to open.
    open: Option<Box<Release>>,
    demo: Option<Demo>,
}

impl Default for UpdateCheck {
    fn default() -> Self {
        let mut check = UpdateCheck::with(Box::new(|ctx| start(ctx, sources())));
        check.may_look = looks_by_itself();
        check.demo()
    }
}

impl UpdateCheck {
    /// With `start` doing the checking.
    fn with(start: Start) -> UpdateCheck {
        UpdateCheck {
            start,
            running: None,
            asked: false,
            last: None,
            looked: None,
            may_look: false,
            open: None,
            demo: None,
        }
    }

    /// The person asks: a check starts, unless one runs, which is then theirs.
    fn ask(&mut self, ctx: &egui::Context) {
        self.asked = true;
        self.last = None;
        self.begin(ctx);
    }

    fn begin(&mut self, ctx: &egui::Context) {
        if self.running.is_none() {
            self.looked = Some(Instant::now());
            self.running = Some((self.start)(ctx));
        }
    }

    /// Looks without being asked when it is time ([`mcl_update::when`]) and the person's switch is
    /// `on`. Called at each frame.
    pub fn by_itself(&mut self, ctx: &egui::Context, on: bool) {
        if !self.may_look || self.running.is_some() {
            return;
        }
        match mcl_update::when::due(on, self.looked, Instant::now()) {
            Ok(()) => {
                self.asked = false;
                self.begin(ctx);
            }
            Err(Some(left)) => ctx.request_repaint_after(left),
            Err(None) => {}
        }
    }

    /// The release whose window is to open now: one the person's check found, or whose line they
    /// clicked.
    pub fn to_open(&mut self) -> Option<Release> {
        self.open.take().map(|release| *release)
    }

    /// Takes the running check's outcome once it is there.
    fn poll(&mut self) {
        let Some(running) = &self.running else {
            return;
        };
        let outcome = match running.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Disconnected) => Outcome::Failed,
            Err(TryRecvError::Empty) => return,
        };
        self.running = None;
        let asked = std::mem::take(&mut self.asked);
        match &outcome {
            Outcome::Newer(release) if asked => self.open = Some(release.clone()),
            // By itself, only news is said; what the bar said before stays.
            Outcome::NoNewer | Outcome::Failed if !asked => return,
            _ => {}
        }
        self.last = Some(outcome);
    }

    /// The newer release the line names, for a click on it.
    fn newer(&self) -> Option<&Release> {
        match &self.last {
            Some(Outcome::Newer(release)) if !(self.asked && self.running.is_some()) => {
                Some(release)
            }
            _ => None,
        }
    }

    /// The line beside the version; none before the first check.
    fn note(&self) -> Option<String> {
        if self.asked && self.running.is_some() {
            return Some("Checking for updates...".to_owned());
        }
        Some(match self.last.as_ref()? {
            Outcome::NoNewer => "No newer version found".to_owned(),
            Outcome::Newer(release) => format!("Version {} is available", release.version),
            Outcome::Failed => "Couldn't check for updates. Try again later.".to_owned(),
        })
    }
}

/// Whether this build looks for a newer version by itself: none does until that is switched on
/// ([`crate::abilities::LOOK_FOR_UPDATES`]), then every build people get does. A debug or
/// `dev` build doesn't, except at a made-up release on this computer ([`all_loopback`]), so that no
/// test copy asks GitHub at each start.
fn looks_by_itself() -> bool {
    may_look(
        crate::abilities::LOOK_FOR_UPDATES,
        cfg!(any(debug_assertions, feature = "dev")),
        &sources(),
    )
}

fn may_look(switched_on: bool, test_build: bool, sources: &Sources) -> bool {
    switched_on && (!test_build || all_loopback(sources))
}

/// Where the check reads: GitHub. The variables that point it elsewhere (mcl-update's
/// `MCL_UPDATE_*`) are for test copies, so only debug and `dev` builds read them, as they do the
/// other test switches.
fn sources() -> Sources {
    if cfg!(any(debug_assertions, feature = "dev")) {
        Sources::from_env()
    } else {
        Sources::github()
    }
}

/// Runs mcl-update's check on a thread of its own: the window never waits for the network.
fn start(ctx: &egui::Context, sources: Sources) -> Receiver<Outcome> {
    let (answer, answered) = channel();
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new()
        .name("update check".into())
        .spawn(move || {
            let outcome = crate::caught::catch(|| look(&sources)).unwrap_or_else(|panic| {
                let why = crate::caught::text(&*panic);
                tracing::error!("the update check panicked: {why}");
                Outcome::Failed
            });
            let _ = answer.send(outcome);
            ctx.request_repaint();
        });
    // A thread that didn't start dropped its sender: the bar reads that as a failed check.
    if let Err(e) = spawned {
        tracing::warn!("no thread for the update check ({e})");
    }
    answered
}

/// One check, on this thread.
fn look(sources: &Sources) -> Outcome {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            tracing::warn!("the update check couldn't start ({e})");
            return Outcome::Failed;
        }
    };
    let found = runtime.block_on(async {
        let net = Net::new().map_err(|e| e.to_string())?;
        let check = mcl_update::check(&net, sources, mcl_version::VERSION, Install::detect());
        match tokio::time::timeout(TIME_LIMIT, check).await {
            Ok(found) => found.map_err(|e| e.to_string()),
            Err(_) => Err(format!("no answer in {} s", TIME_LIMIT.as_secs())),
        }
    });
    // Not waiting for a name lookup that outlived the check.
    runtime.shutdown_background();
    match found {
        Ok(Found::Latest) => {
            tracing::info!("update check: no newer version");
            Outcome::NoNewer
        }
        Ok(Found::Newer(release)) => {
            tracing::info!("update check: version {} is available", release.version);
            Outcome::Newer(Box::new(release))
        }
        Err(why) => {
            tracing::warn!("update check: {why}");
            Outcome::Failed
        }
    }
}

/// Development only: a state of the bar for screenshots (`MCL_UPDATE_BAR`, in debug and `dev`
/// builds), as test copies are never given real mouse or keyboard input. `hover`, `press`,
/// `focus`, `checking`, `latest`, `newer` and `failed` only show that state; `check` starts a
/// real check, as a click does, and only against a made-up release on this computer
/// (`MCL_UPDATE_FEED`, `MCL_UPDATE_WEB` and `MCL_UPDATE_RAW` all at `http://127.0.0.1:<port>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Demo {
    Hover,
    Press,
    Focus,
    Check,
}

impl UpdateCheck {
    /// The check as `MCL_UPDATE_BAR` asks to show it.
    fn demo(mut self) -> UpdateCheck {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return self;
        }
        match std::env::var("MCL_UPDATE_BAR").as_deref() {
            Ok("hover") => self.demo = Some(Demo::Hover),
            Ok("press") => self.demo = Some(Demo::Press),
            Ok("focus") => self.demo = Some(Demo::Focus),
            Ok("check") => self.demo = Some(Demo::Check),
            Ok("checking") => {
                let (answer, answered) = channel();
                // Never answered, nor closed, which would read as a failed check.
                std::mem::forget(answer);
                self.asked = true;
                self.running = Some(answered);
            }
            Ok("latest") => self.last = Some(Outcome::NoNewer),
            Ok("newer") => self.last = Some(Outcome::Newer(Box::new(example()))),
            Ok("failed") => self.last = Some(Outcome::Failed),
            _ => {}
        }
        self
    }
}

/// The made-up release that development's switches show (`MCL_UPDATE_BAR=newer`,
/// `MCL_UPDATE_WINDOW`).
pub fn example() -> Release {
    Release {
        version: "9.9.9".to_owned(),
        date: "2027-03-04".to_owned(),
        notes:
            "### Added\n\n- **Dark mode** follows Windows, and can be picked by hand in Options > \
                Settings.\n- System Info shows the temperature of each drive that gives one.\n\n\
                ### Fixed\n\n- The list of programs keeps its place when it is read again.\n"
                .to_owned(),
        page: String::new(),
        assets: Vec::new(),
    }
}

/// Whether every address of `sources` is a server on this computer: the only ones
/// `MCL_UPDATE_BAR=check` may ask, and that a test copy looks at by itself. All three, as a refusal from the feed sends the check on to the
/// other two.
fn all_loopback(sources: &Sources) -> bool {
    [&sources.feed, &sources.web, &sources.raw]
        .into_iter()
        .all(|at| loopback(at))
}

/// Whether `at` is `http://127.0.0.1:<port>`, with or without a path.
fn loopback(at: &str) -> bool {
    at.strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split('/').next())
        .is_some_and(|port| port.parse::<u16>().is_ok())
}

/// The bar's dim text left of the link: the version line and a middle dot between them
/// (`v0.1.0 (64-bit) · `). Our addition to the reference's bottom bar (docs/spec/bottom-bar.md).
fn version_text(version: &str) -> String {
    format!("{version} · ")
}

/// The link's own id (its keyboard focus is kept by it).
pub fn link_id() -> Id {
    Id::unique("mcl-update-link")
}

/// What the link reaches: its text cell, from its pen at `left` to `right`, 2 px to each side (the
/// margin its text is drawn with, so the text never sticks out; on the left that is within the
/// space that ends the version's text) and 3 px above and below; on whole physical pixels at
/// `ppp` pixels per point.
fn link_box(left: f32, right: f32, top: f32, ppp: f32) -> Rect {
    let snap = |v: f32| (v * ppp).round() / ppp;
    let side = (2.0 * ppp).ceil() / ppp;
    let pen = snap(left);
    let end = pen + snap(right - left);
    Rect::from_min_max(
        pos2(pen - side, snap(top - 3.0)),
        pos2(end + side, snap(top + m::LINK_H + 3.0)),
    )
}

/// Draws the bar at `r` in the theme `t`, and runs the link and its check.
pub fn show(ui: &mut Ui, r: Rect, t: &Theme, version: &str, check: &mut UpdateCheck) {
    ui.painter().rect_filled(r, 0.0, t.header_bg);
    let right = r.max.x - m::LINK_RIGHT_MARGIN;
    let top = r.min.y + m::LINK_TOP;
    // The version, dim and not part of the link, ends where the link's pen starts.
    let link_left = right - text::width(ui, LINK_TEXT, LINK);
    let around = link_box(link_left, right, top, ui.ctx().pixels_per_point());

    check.poll();
    let link = ui.interact(around, link_id(), Sense::click());
    // egui gives a control the pointer from a few pixels away too; here that would be on the
    // version, which isn't part of the link. No pointer: a key or a screen reader.
    let inside = |p: Option<egui::Pos2>| p.is_none_or(|p| around.contains(p));
    let clicked = link.clicked() && inside(link.interact_pointer_pos());
    let over = link.hovered() && inside(link.hover_pos());
    // A key held down clicks again and again: only its first press counts.
    let held_key = ui.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                Event::Key {
                    key: Key::Enter | Key::Space,
                    pressed: true,
                    repeat: true,
                    ..
                }
            )
        })
    });
    if clicked && !held_key {
        check.ask(ui.ctx());
    }
    match check.demo {
        Some(Demo::Focus) => {
            link.request_focus();
            crate::list::show_focus_marks(ui.ctx());
        }
        Some(Demo::Check) => {
            check.demo = None;
            if all_loopback(&sources()) {
                check.ask(ui.ctx());
            } else {
                tracing::warn!(
                    "MCL_UPDATE_BAR=check needs MCL_UPDATE_FEED, _WEB and _RAW on 127.0.0.1"
                );
            }
        }
        _ => {}
    }
    let busy = check.asked && check.running.is_some();
    link.widget_info(|| WidgetInfo::labeled(accesskit::Role::Link, true, LINK_TEXT));
    if busy {
        ui.ctx()
            .accesskit_node_builder(link.id, |node| node.set_busy());
    }
    let demo = check.demo;
    let held = (over && link.is_pointer_button_down_on()) || demo == Some(Demo::Press);
    let hovered = over || demo == Some(Demo::Hover);
    let (fg, bg) = if busy {
        (t.link_busy, t.header_bg)
    } else if held {
        (t.link_press, t.link_press_bg)
    } else if hovered {
        (t.link_hover, t.header_bg)
    } else {
        (t.link, t.header_bg)
    };
    if over && !busy {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // From left to right: a text's cell reaches a little past its end, under the next one.
    let version = version_text(version);
    if let Some(note) = check.note() {
        let note_right = link_left - text::width(ui, &version, UI);
        if draw_note(ui, note_right, top, &note, t, check.newer().is_some()) {
            check.open = check.newer().cloned().map(Box::new);
        }
    }
    text::draw_right(ui, link_left, top, &version, UI, t.header_sub, t.header_bg);
    if bg != t.header_bg {
        crate::widgets::fill_px(ui, around, bg);
    }
    text::draw_right(ui, right, top, LINK_TEXT, LINK, fg, bg);
    // Not while another window has the keys (a screenshot's copy never has them).
    let focused = link.has_focus() || demo == Some(Demo::Focus);
    if focused && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, around, t.link);
    }
    crate::icons::size_grip(ui.painter(), r.max, t.grip_light, t.grip_dark);
}

/// How the check goes, in a line that ends at `right`; a screen reader says it when it changes. A
/// newer version's is a link that opens its window (`opens`); whether it was clicked.
fn draw_note(ui: &Ui, right: f32, top: f32, note: &str, t: &Theme, opens: bool) -> bool {
    const AFTER: &str = " · ";
    let shown = format!("{note}{AFTER}");
    let left = right - text::width(ui, &shown, UI);
    let end = if opens {
        right - text::width(ui, AFTER, UI)
    } else {
        right
    };
    let line = Rect::from_min_max(pos2(left, top), pos2(end, top + m::LINK_H));
    let (sense, role) = if opens {
        (Sense::click(), accesskit::Role::Link)
    } else {
        (Sense::hover(), accesskit::Role::Label)
    };
    let line = ui.interact(line, Id::unique("mcl-update-note"), sense);
    if opens {
        let colour = if line.hovered() { t.link_hover } else { t.link };
        text::draw_right(ui, right, top, AFTER, UI, t.bar_note, t.header_bg);
        text::draw_right(ui, end, top, note, LINK, colour, t.header_bg);
    } else {
        text::draw_right(ui, right, top, &shown, UI, t.bar_note, t.header_bg);
    }
    line.widget_info(|| WidgetInfo::labeled(role, true, note));
    ui.ctx().accesskit_node_builder(line.id, |node| {
        node.set_live(accesskit::Live::Polite);
    });
    if opens && line.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if opens && line.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, line.rect.expand(2.0), t.link);
    }
    opens && line.clicked()
}

#[cfg(test)]
mod tests;
