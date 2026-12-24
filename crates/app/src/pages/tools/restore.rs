//! Tools > System Restore (#25): the restore points, whether each drive is protected and the room that
//! takes (docs/spec/system-restore.md). The facts and the rules are `mcl_restore`'s; this file draws
//! them and asks before an act. Making and removing a point are off (`abilities.rs`); opening Windows'
//! own System Restore is on.
//!
//! The page is read as Startup is: when it opens, when the window is used again and with F5, on a
//! thread of its own. The drives come first (the registry answers at once), then the points, then
//! the room; each shows as soon as it is there.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_changes::{RunProgress, RunStage};
use mcl_restore::{
    Drive, Keep, Limit, Maker, Point, Points, Protection, Question, Remover, Room, Why, acts, read,
};

use crate::abilities::{DELETE_FOR_GOOD, MAKE_RESTORE_POINT, REMOVE_RESTORE_POINT};
use crate::appicons::{Known, Stock};
use crate::list::{Command, SortKey, focus_mark};
use crate::metrics::Place;
use crate::pages::custom::{px, size_text};
use crate::pages::dialog::{self, Pressed};
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};

/// Removing a point works for people: both of its constants say so.
const REMOVE: bool = REMOVE_RESTORE_POINT && DELETE_FOR_GOOD;

// Neither act has been tried on a real Windows yet. The change that turns one on has done that,
// and takes its line away.
const _: () = assert!(!MAKE_RESTORE_POINT, "not tried in a test machine yet");
const _: () = assert!(!REMOVE, "not tried in a test machine yet");

/// How long a piece of the reading may take: WMI gives up on connecting only after a minute.
const PATIENCE: Duration = Duration::from_secs(90);

const POINT_COLS: [Col; 4] = [
    Col {
        icon: true,
        ..Col::new("Description", 290.0)
    },
    Col::new("Kind", 130.0),
    Col::new("Date", 120.0),
    Col {
        right: true,
        ..Col::new("Number", 60.0)
    },
];

const DRIVE_COLS: [Col; 4] = [
    Col {
        icon: true,
        ..Col::new("Drive", 170.0)
    },
    Col::new("Protection", 120.0),
    Col {
        bar: true,
        ..Col::new("Room used", 150.0)
    },
    Col::new("Limit", 130.0),
];

/// Why the buttons for the acts are off.
const OFF: &str = "Not available yet: making and removing a restore point come once each has been \
                   tried on test machines.";

/// Why the newest one has no removal, on the page before anybody asks.
const NEWEST: &str = "The newest restore point can never be removed: it is your way back if \
                      something goes wrong next.";

/// What stands in place of asking for the rights, until the job that reads with them is there (#217).
const RIGHTS_OFF: &str = "This needs administrator rights and isn't in this version.";

/// What helps until then.
const RIGHTS_NOW: &str = "To see everything now, close Mister Cleaner, right-click it and choose \
                          \u{201c}Run as administrator\u{201d}.";

const ROOM_NOTE: &str = "The room counts all shadow copies of a drive, a backup program's too.";

const WIZARD: &str = "Opens Windows' own System Restore. It asks before it changes anything.";

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

/// What the reading tells, in this order.
#[derive(Debug, PartialEq)]
pub enum Part {
    /// The drives and their protection; none when they couldn't be listed.
    Drives(Option<Vec<Drive>>),
    /// The points, and each one's time as text, in the same order.
    Points(Result<Points, Why>, Vec<String>),
    /// The drives once more, with their room.
    Room(Vec<Drive>),
}

/// An act the person asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    Make,
    Remove(Point),
}

/// The question that is open.
struct Asking {
    act: Act,
    question: Question,
    scroll: f32,
}

/// An act at work on its thread.
struct Busy {
    /// While a point is being made, what Cancel needs.
    progress: Option<Arc<RunProgress>>,
    ended: Receiver<String>,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    points: Option<Result<Points, Why>>,
    /// Each point's time as text, by its number.
    made: HashMap<u32, String>,
    /// The drives, once they were read; none in it when they couldn't be.
    drives: Option<Option<Vec<Drive>>>,
    /// Every drive's volume seen so far: a drive's row is its place here, so that it keeps its
    /// number when another one comes or goes.
    volumes: Vec<String>,
    point_list: table::State,
    drive_list: table::State,
    icons: Icons,
    reading: Option<Reading<Part, ()>>,
    stands: Option<Stands>,
    /// The last frame the page was drawn in, and whether the window had the focus in it.
    seen: Option<u64>,
    focused: bool,
    asking: Option<Asking>,
    busy: Option<Busy>,
    /// How the last act, or opening Windows' own program, ended.
    said: Option<String>,
    opening: Option<Receiver<Result<(), String>>>,
}

/// The rows' icons: Windows' own System Restore for a point, the shell's drive for a drive.
struct Icons {
    point: Known,
    drive: Known,
}

impl Default for Icons {
    fn default() -> Icons {
        Icons {
            point: Known {
                name: "System Restore".into(),
                exe: Some(r"%SystemRoot%\System32\rstrui.exe".into()),
                ..Known::default()
            },
            drive: Known {
                name: "Drive".into(),
                stock: Some(Stock::DriveFixed),
                ..Known::default()
            },
        }
    }
}

// ---- Reading ----

impl State {
    fn take(&mut self, part: Part) {
        match part {
            Part::Drives(drives) => {
                for d in drives.iter().flatten() {
                    if !self.volumes.contains(&d.volume.id) {
                        self.volumes.push(d.volume.id.clone());
                    }
                }
                self.drives = Some(drives);
                self.drive_list.changed();
            }
            Part::Room(drives) => {
                self.drives = Some(Some(drives));
                self.drive_list.changed();
            }
            Part::Points(points, made) => {
                self.made = match &points {
                    Ok(p) => p.all.iter().map(|p| p.number).zip(made).collect(),
                    Err(_) => HashMap::new(),
                };
                self.points = Some(points);
                self.point_list.changed();
            }
        }
    }

    /// Starts a reading when one is due, and takes in what the running one has told.
    fn update(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let (focused, asked) = ui.input(|i| (i.focused, i.key_pressed(Key::F5)));
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        let back = focused && !self.focused;
        (self.seen, self.focused) = (Some(frame), focused);
        if opened {
            // What was said of an act is old news on the next visit.
            self.said = None;
        }
        let ended = self.look_at_act();
        if (opened || back || asked || ended) && self.reading.is_none() {
            self.start(ui.ctx());
        }
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        for n in news {
            if let News::Rows(part) = n {
                self.take(part);
            }
        }
        self.stands = Some(stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        } else {
            self.reading = None;
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(which) = demo::asked_for() {
            self.made_up(&which);
            return;
        }
        let ctx = ctx.clone();
        self.reading = Reading::start(&THREADS, Instant::now(), read_all, move || {
            ctx.request_repaint();
        })
        .map(|r| r.waiting(PATIENCE));
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
    }

    /// The state `MCL_TOOLS_DEMO` asks for.
    fn made_up(&mut self, which: &str) {
        let made_up = made_up::of(which);
        self.stands = Some(made_up.stands);
        for part in made_up.parts {
            self.take(part);
        }
        // The two questions, for a picture: their button starts nothing.
        let act = match (which, &self.points) {
            ("ask-make", _) => Act::Make,
            ("ask-remove", Some(Ok(p))) => Act::Remove(p.all[2].clone()),
            _ => return,
        };
        self.ask(act);
    }
}

/// The reading itself, on its own thread.
fn read_all(tell: &dyn Fn(News<Part, ()>) -> bool) {
    #[cfg(windows)]
    {
        use crate::win32::restore::{ThisPc, local_time};
        read_from(&ThisPc, &|t| local_time(t), tell);
    }
    // System Restore is Windows' own.
    #[cfg(not(windows))]
    tell(News::Rows(Part::Points(Err(Why::NotHere), Vec::new())));
}

/// Reads `pc`, piece by piece, until nobody listens any more. `local` writes a time as the PC's
/// clock shows it.
#[cfg_attr(not(windows), allow(dead_code))]
fn read_from(
    pc: &dyn mcl_restore::Pc,
    local: &dyn Fn(i64) -> Option<String>,
    tell: &dyn Fn(News<Part, ()>) -> bool,
) {
    let drives = read::drives(pc);
    if !tell(News::Rows(Part::Drives(drives.clone()))) {
        return;
    }
    let points = read::points(pc);
    let time = |p: &Point| p.made.and_then(local).unwrap_or_default();
    let made = match &points {
        Ok(p) => p.all.iter().map(time).collect(),
        Err(why) => {
            tracing::info!("System Restore: the points weren't read ({why:?})");
            Vec::new()
        }
    };
    if !tell(News::Rows(Part::Points(points, made))) {
        return;
    }
    if let Some(mut drives) = drives {
        read::room(pc, &mut drives);
        tell(News::Rows(Part::Room(drives)));
    }
}

// ---- Words ----

/// "Not known" for a date Windows gave in no form a date has.
const NO_DATE: &str = "Not known";

impl State {
    fn list(&self) -> &[Point] {
        match &self.points {
            Some(Ok(points)) => &points.all,
            _ => &[],
        }
    }

    fn all_drives(&self) -> &[Drive] {
        match &self.drives {
            Some(Some(drives)) => drives,
            _ => &[],
        }
    }

    fn time(&self, point: &Point) -> &str {
        match self.made.get(&point.number) {
            Some(t) if !t.is_empty() => t,
            _ => NO_DATE,
        }
    }

    /// Whether something couldn't be read for want of administrator rights.
    fn wants_rights(&self) -> bool {
        matches!(self.points, Some(Err(Why::Rights)))
            || self
                .all_drives()
                .iter()
                .any(|d| d.room == Room::NotRead(Why::Rights))
    }

    /// Whether System Restore is off on every drive.
    fn off(&self) -> bool {
        let drives = self.all_drives();
        !drives.is_empty()
            && drives
                .iter()
                .all(|d| matches!(d.protection, Protection::Off | Protection::OffByPolicy))
    }

    /// Said in place of the points when there are none to show.
    fn no_points(&self) -> Option<String> {
        Some(match &self.points {
            Some(Ok(p)) if !p.all.is_empty() => return None,
            Some(Ok(p)) if p.unread > 0 => {
                "Windows listed restore points that couldn't be read.".into()
            }
            Some(Ok(_)) if self.off() => {
                "There are no restore points: System Restore is off on every drive.".into()
            }
            Some(Ok(_)) => "There are no restore points yet.".into(),
            Some(Err(Why::Rights)) => {
                "Windows shows the restore points only to an administrator.".into()
            }
            Some(Err(Why::NotHere)) => "This Windows has no System Restore.".into(),
            Some(Err(why)) => format!(
                "The restore points couldn't be read: {}. Press F5 to try again.",
                why.says()
            ),
            None => match self.stands {
                None | Some(Stands::Reading) => "Reading the restore points…".into(),
                Some(Stands::Late) => {
                    "Windows didn't answer in time. Press F5 to try again.".into()
                }
                _ => "The restore points couldn't be read. Press F5 to try again.".into(),
            },
        })
    }

    fn no_drives(&self) -> Option<&'static str> {
        match &self.drives {
            Some(Some(d)) if !d.is_empty() => None,
            Some(Some(_)) => Some("There is no drive that System Restore could protect."),
            None if matches!(self.stands, None | Some(Stands::Reading)) => {
                Some("Reading the drives…")
            }
            _ => Some("The drives couldn't be read. Press F5 to try again."),
        }
    }

    /// The line above the lists.
    fn summary(&self) -> String {
        if let Some(busy) = &self.busy {
            return match busy.progress.as_ref().map(|p| p.stage()) {
                None => "Removing the restore point…".into(),
                Some(RunStage::Asking) => "Asking Windows for a restore point…".into(),
                Some(RunStage::Making) => {
                    "Windows is making the restore point. It can take minutes on a slow disk."
                        .into()
                }
                Some(_) => "Waiting until Windows lists the restore point…".into(),
            };
        }
        if let Some(said) = &self.said {
            return said.clone();
        }
        let mut s = match &self.points {
            Some(Ok(p)) => match &p.all[..] {
                [] => "No restore points".into(),
                [one] => format!("1 restore point, made {}", self.time(one)),
                [first, ..] => format!(
                    "{} restore points, the newest made {}",
                    p.all.len(),
                    self.time(first)
                ),
            },
            _ => String::from("Restore points and the drives they protect"),
        };
        if let Some(Ok(p)) = &self.points
            && p.unread > 0
        {
            s += &format!(". {} more couldn't be read", p.unread);
        }
        if self.stands == Some(Stands::Late) && self.points.is_some() {
            s += ". The room wasn't read in time";
        }
        s
    }

    /// The one point that is selected.
    fn picked(&self) -> Option<&Point> {
        let ids: Vec<usize> = self.list().iter().map(|p| p.number as usize).collect();
        match self.point_list.list.sel.ids_in(&ids)[..] {
            [id] => self.list().iter().find(|p| p.number as usize == id),
            _ => None,
        }
    }

    /// Why the Remove button is off; none when it is on.
    fn why_no_removal(&self) -> Option<String> {
        if !REMOVE {
            return Some(OFF.into());
        }
        let (Some(Ok(points)), Some(point)) = (&self.points, self.picked()) else {
            return Some("Select one restore point first.".into());
        };
        acts::may_remove(points, point).err().map(Keep::says)
    }
}

/// The points' rows.
struct PointRows<'a>(&'a State);

impl PointRows<'_> {
    fn point(&self, id: usize) -> Option<&Point> {
        self.0.list().iter().find(|p| p.number as usize == id)
    }
}

impl Rows for PointRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(p) = self.point(id) else {
            return String::new();
        };
        match col {
            0 if p.description.is_empty() => "No description".into(),
            0 => p.description.clone(),
            1 => p.kind(),
            2 => self.0.time(p).into(),
            _ => p.number.to_string(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(p) = self.point(id) else {
            return SortKey::Missing;
        };
        match col {
            0 if p.description.is_empty() => SortKey::Missing,
            2 => p.made.map_or(SortKey::Missing, |t| SortKey::Num(t as f64)),
            3 => SortKey::Num(f64::from(p.number)),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(p) = self.point(id) else {
            return String::new();
        };
        let date = match self.0.time(p) {
            NO_DATE => "date not known".into(),
            t => format!("made {t}"),
        };
        format!(
            "{}, {}, {date}, number {}",
            self.cell(id, 0),
            p.kind(),
            p.number
        )
    }

    fn icon(&self, _id: usize) -> Option<&Known> {
        Some(&self.0.icons.point)
    }

    fn note(&self, id: usize) -> Option<String> {
        let Some(Ok(points)) = &self.0.points else {
            return None;
        };
        let newest = points.newest()?;
        (newest.number as usize == id).then(|| Keep::Newest.says())
    }
}

/// The drives' rows, by their volume's place in [`State::volumes`].
struct DriveRows<'a>(&'a State);

impl DriveRows<'_> {
    fn drive(&self, id: usize) -> Option<&Drive> {
        let volume = self.0.volumes.get(id)?;
        self.0.all_drives().iter().find(|d| d.volume.id == *volume)
    }

    fn room(&self, drive: &Drive) -> String {
        match &drive.room {
            Room::Reading if self.0.stands == Some(Stands::Reading) => "Reading…".into(),
            Room::Reading => "Not read in time".into(),
            Room::Nothing => "None".into(),
            Room::Taken { used, .. } => match drive.share() {
                Some(share) => format!("{} ({}%)", size_text(*used), percent(share)),
                None => size_text(*used),
            },
            Room::NotRead(Why::Rights) => "Administrators only".into(),
            Room::NotRead(_) => "Couldn't be read".into(),
        }
    }

    fn limit(&self, drive: &Drive) -> String {
        let Room::Taken { limit, .. } = &drive.room else {
            return String::new();
        };
        match (limit, drive.volume.size) {
            (Limit::Bytes(n), Some(all)) if all > 0 => {
                let share = (*n as f64 / all as f64).min(1.0) as f32;
                format!("{} ({}% of it)", size_text(*n), percent(share))
            }
            (Limit::Bytes(n), _) => size_text(*n),
            (Limit::None, _) => "No limit".into(),
            (Limit::NotKnown, _) => "Not known".into(),
        }
    }
}

/// A share as people read it: something is never "0", and not all is never "100".
fn percent(share: f32) -> String {
    match share * 100.0 {
        0.0 => "0".into(),
        p if p < 1.0 => "under 1".into(),
        p if p > 99.0 && p < 100.0 => "99".into(),
        p => format!("{p:.0}"),
    }
}

impl Rows for DriveRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(d) = self.drive(id) else {
            return String::new();
        };
        match col {
            0 if d.volume.label.is_empty() => d.volume.place.clone(),
            0 => format!("{} ({})", d.volume.label, d.volume.place),
            1 => match d.protection {
                Protection::On => "On",
                Protection::Off => "Off",
                Protection::OffByPolicy => "Off by a policy",
                Protection::NotKnown => "Not known",
            }
            .into(),
            2 => self.room(d),
            _ => self.limit(d),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(d) = self.drive(id) else {
            return SortKey::Missing;
        };
        match (col, &d.room) {
            (0, _) => SortKey::text(&d.volume.place),
            (1, _) => SortKey::text(&self.cell(id, 1)),
            (2, Room::Taken { used, .. }) => SortKey::Num(*used as f64),
            (3, Room::Taken { limit, .. }) => match limit {
                Limit::Bytes(n) => SortKey::Num(*n as f64),
                Limit::None => SortKey::Num(f64::INFINITY),
                Limit::NotKnown => SortKey::Missing,
            },
            _ => SortKey::Missing,
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(d) = self.drive(id) else {
            return String::new();
        };
        let mut s = format!(
            "{}, protection: {}, room used: {}",
            self.cell(id, 0),
            self.cell(id, 1),
            self.cell(id, 2)
        );
        let limit = self.limit(d);
        if !limit.is_empty() {
            s += &format!(", limit: {limit}");
        }
        s
    }

    fn icon(&self, _id: usize) -> Option<&Known> {
        Some(&self.0.icons.drive)
    }

    fn share(&self, id: usize, col: usize) -> Option<f32> {
        self.drive(id).filter(|_| col == 2)?.share()
    }

    fn note(&self, id: usize) -> Option<String> {
        let d = self.drive(id)?;
        Some(match (&d.room, d.protection) {
            (Room::Taken { on: Some(on), .. }, _) => {
                match read::place_of(self.0.all_drives(), on) {
                    Some(place) => format!("Its shadow copies are kept on {place}"),
                    None => "Its shadow copies are kept on another drive".into(),
                }
            }
            (_, Protection::NotKnown) => {
                "Windows didn't say clearly whether System Restore protects this drive".into()
            }
            (_, Protection::OffByPolicy) => {
                "A policy of this PC turns System Restore off on every drive".into()
            }
            _ => return None,
        })
    }
}

// ---- Acts ----

/// Whether Mister Cleaner does `act` for people.
fn there(act: &Act) -> bool {
    match act {
        Act::Make => MAKE_RESTORE_POINT,
        Act::Remove(_) => REMOVE,
    }
}

/// Does `act` on `windows`; what is said afterwards.
fn run(act: &Act, progress: &RunProgress, windows: &mut (impl Remover + Maker)) -> String {
    match act {
        Act::Make => acts::make(windows, progress).says(),
        Act::Remove(point) => acts::remove(windows, point).says(),
    }
}

impl State {
    /// Opens the question for `act`.
    fn ask(&mut self, act: Act) {
        let question = match &act {
            Act::Make => acts::ask_make(),
            Act::Remove(point) => acts::ask_remove(point, self.time(point)),
        };
        self.asking = Some(Asking {
            act,
            question,
            scroll: 0.0,
        });
    }

    /// Starts `act` on a thread of its own, once the person has said yes. Whatever led here, an act
    /// that isn't there for people yet is refused.
    fn begin(&mut self, ctx: &egui::Context, act: Act) {
        let there = there(&act);
        #[cfg(windows)]
        self.begin_on(ctx, act, there, crate::win32::restore::Restore::default);
        #[cfg(not(windows))]
        let _ = (ctx, act, there);
    }

    /// [`State::begin`], on the System Restore `windows` gives.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn begin_on<W: Remover + Maker>(
        &mut self,
        ctx: &egui::Context,
        act: Act,
        there: bool,
        windows: impl FnOnce() -> W + Send + 'static,
    ) {
        if !there {
            self.said = Some("Nothing was changed: this isn't available yet.".into());
            return;
        }
        if self.busy.is_some() {
            return;
        }
        let progress = RunProgress::new();
        let (tell, ended) = channel();
        let (ctx, shared) = (ctx.clone(), progress.clone());
        let making = act == Act::Make;
        let started = std::thread::Builder::new()
            .name("mcl-restore".into())
            .spawn(move || {
                let said = crate::caught::catch(|| run(&act, &shared, &mut windows()));
                // With no word the page says that it isn't known.
                if let Ok(said) = said {
                    let _ = tell.send(said);
                }
                drop(tell);
                ctx.request_repaint();
            });
        match started {
            Ok(_) => {
                self.said = None;
                self.busy = Some(Busy {
                    progress: making.then_some(progress),
                    ended,
                });
            }
            Err(e) => {
                tracing::error!("System Restore: no thread for the act: {e}");
                self.said = Some("Nothing was changed: it couldn't be started.".into());
            }
        }
    }

    /// Takes in how an act, or opening Windows' own program, ended; true when the lists are to be
    /// read again.
    fn look_at_act(&mut self) -> bool {
        if let Some(opening) = &self.opening {
            match opening.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(())) => (self.opening, self.said) = (None, None),
                Ok(Err(why)) => (self.opening, self.said) = (None, Some(why)),
                Err(TryRecvError::Disconnected) => self.opening = None,
            }
        }
        let Some(busy) = &self.busy else {
            return false;
        };
        self.said = Some(match busy.ended.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(said) => said,
            Err(TryRecvError::Disconnected) => {
                "It isn't known how it ended. The list shows what is there now.".into()
            }
        });
        self.busy = None;
        true
    }

    /// Opens Windows' own System Restore; never from a copy that shows made-up points.
    fn open_wizard(&mut self, ctx: &egui::Context) {
        if self.opening.is_some() || demo::asked_for().is_some() {
            return;
        }
        #[cfg(windows)]
        {
            let (tell, opening) = channel();
            let ctx = ctx.clone();
            let work = move || {
                let done = crate::win32::restore::open_wizard().map_err(|e| {
                    tracing::warn!("System Restore: Windows' own wasn't opened: {e}");
                    match e.kind() {
                        std::io::ErrorKind::NotFound => "This Windows has no System Restore.",
                        _ => "Windows' own System Restore couldn't be opened.",
                    }
                    .to_string()
                });
                let _ = tell.send(done);
                ctx.request_repaint();
            };
            let thread = std::thread::Builder::new().name("mcl-rstrui".into());
            if thread.spawn(work).is_ok() {
                self.opening = Some(opening);
            }
        }
        #[cfg(not(windows))]
        let _ = ctx;
    }

    /// The open question, over the whole window.
    fn question(&mut self, ui: &Ui) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let q = &asking.question;
        let shown = dialog::Dialog {
            id: Id::unique("restore-question"),
            title: &q.title,
            description: &q.words.join(" "),
            button: q.button,
            on: there(&asking.act),
        };
        let mut words = dialog::Plain(&q.words);
        match dialog::show(ui, &shown, &mut asking.scroll, &mut words) {
            None => {}
            Some(Pressed::Cancel) => self.asking = None,
            Some(Pressed::Do) => {
                if let Some(asking) = self.asking.take() {
                    self.begin(ui.ctx(), asking.act);
                }
            }
        }
    }
}

// ---- Drawing ----

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn restore(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let c = theme::get();
    let p = Place::new(r);
    let right = r.right();

    // The strip, the lines around it, and the page under it, as Startup's.
    let wide = right - p.x(256.0);
    px(ui, p.x(256.0), p.y(60.0), wide, 35.0, c.content_bg);
    px_rect(ui, Rect::from_min_max(p.at(257.0, 95.0), r.max), c.page_bg);
    px(ui, p.x(256.0), p.y(94.0), wide, 1.0, c.panel_border);
    px(ui, p.x(256.0), p.y(60.0), 1.0, r.height(), c.panel_border);
    let strip = table::fit(ui, &st.summary(), right - p.x(269.0) - 12.0).0;
    let at = pos2(p.x(269.0), p.y(70.0));
    line(ui, "summary", at, &strip, STRIP, c.panel_text, c.content_bg);

    // The points.
    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(442.0)));
    let area = framed(ui, frame);
    let ids: Vec<usize> = st.list().iter().map(|p| p.number as usize).collect();
    let message = st.no_points();
    let table = Table {
        id: Id::unique("tools-restore"),
        label: "Restore points",
        area,
        head_h: 34.0,
        row_h: 20.0,
        cols: &POINT_COLS,
        ids: &ids,
        levels: &[],
        message: message.as_deref(),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "restore",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.point_list);
    table::show(ui, &table, &PointRows(st), &mut own);
    st.point_list = own;
    if matches!(st.points, Some(Err(Why::Rights))) {
        let at = area.min + vec2(12.0, 62.0);
        lines(ui, "rights-now", at, 560.0, RIGHTS_NOW);
    }

    // The drives.
    let at = pos2(p.x(268.0), p.bottom(450.0));
    line(
        ui,
        "drives",
        at,
        "Protection of the drives",
        UI_BOLD,
        c.panel_text,
        c.page_bg,
    );
    let frame = Rect::from_min_max(
        pos2(p.x(267.0), p.bottom(468.0)),
        pos2(p.right(869.0), p.bottom(598.0)),
    );
    let area = framed(ui, frame);
    let row = |d: &Drive| st.volumes.iter().position(|v| *v == d.volume.id);
    let ids: Vec<usize> = st.all_drives().iter().filter_map(row).collect();
    let table = Table {
        id: Id::unique("tools-restore-drives"),
        label: "Protection of the drives",
        area,
        head_h: 34.0,
        row_h: 20.0,
        cols: &DRIVE_COLS,
        ids: &ids,
        levels: &[],
        message: st.no_drives(),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "restore-drives",
    };
    let mut own = std::mem::take(&mut st.drive_list);
    table::show(ui, &table, &DriveRows(st), &mut own);
    st.drive_list = own;
    let at = pos2(p.x(268.0), p.bottom(603.0));
    line(ui, "room", at, ROOM_NOTE, UI, c.panel_dim, c.page_bg);

    buttons(ui, p, st);
    st.question(ui);
}

/// The column of buttons, and why some are off.
fn buttons(ui: &mut Ui, p: Place, st: &mut State) {
    let x = p.right(879.0);
    let place = |y: f32| Rect::from_min_size(pos2(x, y), vec2(119.0, 33.0));
    let cancel = st
        .busy
        .as_ref()
        .and_then(|b| b.progress.clone())
        .filter(|p| p.can_cancel());
    if let Some(progress) = cancel {
        if button(ui, place(p.y(103.0)), "Cancel", None, "") {
            progress.cancel();
        }
    } else {
        let why = match (MAKE_RESTORE_POINT, &st.points) {
            (false, _) => Some(OFF),
            (_, Some(Err(Why::Rights))) => Some("Making one takes administrator rights."),
            _ if st.busy.is_some() => Some("Something is being done already."),
            _ => None,
        };
        if button(ui, place(p.y(103.0)), "Create...", why, "") {
            st.ask(Act::Make);
        }
    }
    let why = match st.busy {
        Some(_) => Some("Something is being done already.".to_string()),
        None => st.why_no_removal(),
    };
    if button(ui, place(p.y(141.0)), "Remove...", why.as_deref(), "")
        && let Some(point) = st.picked().cloned()
    {
        st.ask(Act::Remove(point));
    }
    if button(ui, place(p.y(179.0)), "Restore...", None, WIZARD) {
        st.open_wizard(ui.ctx());
    }
    let mut y = p.y(222.0);
    let mut say = |id: &str, s: &str| y = lines(ui, id, pos2(x + 1.0, y), 117.0, s) + 8.0;
    say("wizard", WIZARD);
    if !MAKE_RESTORE_POINT || !REMOVE {
        say("off", OFF);
    }
    say("newest", NEWEST);
    if st.wants_rights() {
        say("rights", RIGHTS_OFF);
        button(
            ui,
            place(p.bottom(584.0)),
            "Ask Windows...",
            Some(RIGHTS_OFF),
            "",
        );
    }
}

/// A frame one pixel wide; what is inside it.
fn framed(ui: &Ui, r: Rect) -> Rect {
    let c = theme::get();
    px_rect(ui, r, c.panel_border);
    px_rect(ui, r.shrink(1.0), c.content_bg);
    r.shrink(1.0)
}

/// A line of text, for screen readers too.
fn line(
    ui: &Ui,
    id: &str,
    at: egui::Pos2,
    s: &str,
    style: Style,
    ink: egui::Color32,
    bg: egui::Color32,
) {
    let r = text::draw(ui, at, s, style, ink, bg);
    ui.interact(r, Id::unique(("restore-line", id)), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
}

/// A paragraph in the quieter ink, `width` wide; where it ends. Screen readers have it whole.
fn lines(ui: &Ui, id: &str, at: egui::Pos2, width: f32, s: &str) -> f32 {
    let c = theme::get();
    let mut y = at.y;
    for part in wrap(ui, s, width) {
        // In the table's area the ground is the list's.
        let bg = if width > 200.0 {
            c.content_bg
        } else {
            c.page_bg
        };
        text::draw(ui, pos2(at.x, y), &part, UI, c.panel_dim, bg);
        y += 14.0;
    }
    let r = Rect::from_min_max(at, pos2(at.x + width, y));
    dialog::paragraph(ui, Id::unique(("restore-line", id)), r, s);
    y
}

/// A button; `why` it is off, when it is; `more`: what else a screen reader is told. Whether it was
/// pressed: never one that is off.
fn button(ui: &Ui, r: Rect, name: &str, why: Option<&str>, more: &str) -> bool {
    let c = theme::get();
    let id = Id::unique(("restore-button", name));
    let on = why.is_none();
    let sense = if on { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, id, sense);
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, on, name));
    let (bg, ink) = match (on, resp.hovered()) {
        (false, _) => (c.action_off_bg, c.action_off_text),
        (true, false) => (c.action, c.action_text),
        (true, true) => (c.action_hover, c.action_text),
    };
    px_rect(ui, r, bg);
    text::draw_centered(ui, r.center().x, r.top() + 10.0, name, UI_BOLD, ink, bg);
    if on && resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        focus_mark(ui, r.shrink(3.0), ink);
    }
    let told = why.unwrap_or(more);
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_description(told));
    on && resp.clicked()
}

mod made_up;
#[cfg(test)]
mod tests;
