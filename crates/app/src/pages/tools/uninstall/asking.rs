//! Tools > Uninstall's button (#21): what is started is looked up, the person is asked, and what
//! becomes of it is said beside the list. A question before every start: it can't be switched off and
//! its answer is never kept. The next one waits until the program we started has closed; whether that
//! goes on in a copy of itself can't be seen, so two may be open.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use egui::{Id, Rect, Ui, pos2, vec2};

use crate::pages::custom::lines;
use crate::pages::dialog::{self, Dialog, LINE, Pressed, UNDER, Words};
use crate::pages::table::fit;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{self, Reading, Stands, THREADS};
use crate::tools::uninstall::Program;
use crate::tools::uninstall::run::{News, Not, Question, Yes};
use crate::tools::uninstall::start::{Cant, Start};

/// The PC whose programs are uninstalled: this one, or a made-up one.
pub trait Desk: Send + Sync {
    /// Whether uninstallers are started at all.
    fn is_open(&self) -> bool;
    /// Whether what is started gets an administrator's rights with no question from Windows.
    fn raised(&self) -> bool;
    fn look(&self, p: &Program) -> Result<Start, Cant>;
    fn go(&self, yes: Yes, tell: &dyn Fn(News) -> bool);
}

/// This PC.
struct Here;

#[cfg(windows)]
impl Desk for Here {
    fn is_open(&self) -> bool {
        crate::win32::uninstaller::is_open()
    }
    fn raised(&self) -> bool {
        crate::win32::is_elevated() != Some(false)
    }
    fn look(&self, p: &Program) -> Result<Start, Cant> {
        crate::win32::uninstaller::look(p)
    }
    fn go(&self, yes: Yes, tell: &dyn Fn(News) -> bool) {
        crate::win32::uninstaller::go(yes, tell);
    }
}

// Only Windows has programs of this kind.
#[cfg(not(windows))]
impl Desk for Here {
    fn is_open(&self) -> bool {
        false
    }
    fn raised(&self) -> bool {
        false
    }
    fn look(&self, _: &Program) -> Result<Start, Cant> {
        Err(Cant::Unread)
    }
    fn go(&self, _: Yes, tell: &dyn Fn(News) -> bool) {
        tell(News::Not(Not::Closed));
    }
}

/// The made-up programs' PC, for pictures: it finds an uninstaller for each, and starts none.
struct MadeUp(String);

impl Desk for MadeUp {
    fn is_open(&self) -> bool {
        demo::STARTS.contains(&self.0.as_str())
    }
    fn raised(&self) -> bool {
        self.0 == "ask-raised"
    }
    fn look(&self, p: &Program) -> Result<Start, Cant> {
        Ok(demo::start(&self.0, p))
    }
    fn go(&self, _: Yes, tell: &dyn Fn(News) -> bool) {
        tell(News::Open);
        tell(News::Closed {
            listed: Some(true),
            code: Some(0),
        });
    }
}

/// How it stands.
#[derive(Default)]
enum At {
    #[default]
    Nothing,
    /// What would be started is being looked up.
    Looking(Program, Reading<Result<Start, Cant>, ()>),
    Asking(Asked),
    /// Nothing was started, and why.
    Said(String),
}

/// The question on the page.
struct Asked {
    question: Question,
    scroll: f32,
    /// The whole command was in sight when the box was last drawn.
    readable: bool,
}

impl Asked {
    fn new(question: Question) -> Asked {
        Asked {
            question,
            scroll: 0.0,
            readable: false,
        }
    }
}

/// An uninstaller after the yes: what is told of it, and the last of it.
struct Going {
    name: String,
    /// The program as the list had it; none in some tests.
    program: Option<Program>,
    installer: bool,
    /// None once it is over.
    news: Option<Receiver<News>>,
    last: Option<News>,
    /// The person said not to wait for it. What it still tells is taken in all the same.
    left: bool,
}

pub struct Asking {
    desk: Arc<dyn Desk>,
    open: Option<bool>,
    at: At,
    /// What was started, the newest last; an earlier one as long as there may be news of it.
    going: Vec<Going>,
}

impl Default for Asking {
    fn default() -> Asking {
        // Made-up programs are never looked for on this PC, nor is anything started for them.
        let desk: Arc<dyn Desk> = match demo::asked_for() {
            Some(which) => Arc::new(MadeUp(which)),
            None => Arc::new(Here),
        };
        Asking::on(desk)
    }
}

impl Asking {
    pub fn on(desk: Arc<dyn Desk>) -> Asking {
        Asking {
            desk,
            open: None,
            at: At::Nothing,
            going: Vec::new(),
        }
    }

    /// Whether uninstallers are started at all; asked once.
    pub fn is_open(&mut self) -> bool {
        *self.open.get_or_insert_with(|| self.desk.is_open())
    }

    /// Why the button can't be pressed with `chosen` programs selected; none when it can.
    pub fn off(&self, chosen: usize) -> Option<&'static str> {
        match &self.at {
            At::Looking(..) | At::Asking(..) => Some("The uninstaller is being looked up."),
            _ if self.waits() => Some("An uninstaller is open."),
            _ => (chosen != 1).then_some("Select one program to uninstall it."),
        }
    }

    /// Whether an uninstaller that is open, or being started, keeps the button off.
    pub fn waits(&self) -> bool {
        self.going.iter().any(Going::is_open)
    }

    /// Another one may be started although this one is open. It ends only our waiting: the
    /// uninstaller isn't touched, and when it closes after all, that is still told.
    pub fn dont_wait(&mut self) {
        for g in self.going.iter_mut().filter(|g| g.is_open()) {
            g.left = true;
        }
    }

    /// The button was pressed for `p`: looks up what would be started, on a thread.
    pub fn press(&mut self, ctx: &egui::Context, p: Program) {
        if self.off(1).is_some() || !self.is_open() {
            return;
        }
        let (desk, asked, ctx) = (self.desk.clone(), p.clone(), ctx.clone());
        let look = move |tell: &dyn Fn(reading::News<_, ()>) -> bool| {
            tell(reading::News::Rows(desk.look(&asked)));
        };
        let wake = move || ctx.request_repaint();
        self.at = match Reading::start(&THREADS, Instant::now(), look, wake) {
            Some(reading) => At::Looking(p, reading),
            None => At::Said(LATE.into()),
        };
    }

    /// Takes in what was told, and shows the question. True when the list may have changed.
    pub fn update(&mut self, ui: &Ui) -> bool {
        self.looked(ui);
        self.ask(ui);
        let mut changed = false;
        for g in &mut self.going {
            changed |= g.hear();
        }
        changed
    }

    fn looked(&mut self, ui: &Ui) {
        let At::Looking(program, reading) = &mut self.at else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        let found = news.into_iter().find_map(|n| match n {
            reading::News::Rows(found) => Some(found),
            reading::News::Detail(..) => None,
        });
        self.at = match (found, stands) {
            (Some(Ok(start)), _) => {
                let program = program.clone();
                At::Asking(Asked::new(Question { program, start }))
            }
            (Some(Err(why)), _) => At::Said(why.why().into()),
            (None, Stands::Reading) => {
                // The limit passes without news to wake the window.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
                return;
            }
            (None, Stands::Late) => At::Said(LATE.into()),
            (None, Stands::Done | Stands::Failed) => At::Said(FAILED.into()),
        };
    }

    fn ask(&mut self, ui: &Ui) {
        let At::Asking(asked) = &mut self.at else {
            return;
        };
        let left = self.going.iter().filter(|g| g.may_be_open());
        let left: Vec<&str> = left.map(|g| g.name.as_str()).collect();
        let mut words = Told::new(&asked.question, self.desk.raised(), &left);
        let d = Dialog {
            id: Id::unique("uninstall-question"),
            title: "Uninstall this program?",
            description: &words.said(),
            button: "Start uninstaller",
            on: asked.readable,
        };
        let pressed = dialog::show(ui, &d, &mut asked.scroll, &mut words);
        if asked.readable != words.readable {
            // The button follows what was just drawn.
            asked.readable = words.readable;
            ui.ctx().request_repaint();
        }
        match pressed {
            Some(Pressed::Cancel) => self.at = At::Nothing,
            Some(Pressed::Do) if words.readable => {
                if let At::Asking(asked) = std::mem::take(&mut self.at) {
                    self.start(ui.ctx(), asked.question);
                }
            }
            _ => {}
        }
    }

    /// The person said yes to `question`. The thread waits as long as the uninstaller is open: it
    /// isn't one of the readings, which have a limit.
    fn start(&mut self, ctx: &egui::Context, question: Question) {
        let name = short(&question.program.name, NAME);
        let program = Some(question.program.clone());
        let installer = question.start.product.is_some();
        let yes = question.yes();
        let (desk, ctx) = (self.desk.clone(), ctx.clone());
        let (tell, news) = mpsc::channel();
        let work = move || {
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            let done = crate::caught::catch(|| {
                desk.go(yes, &|n| {
                    let heard = tell.send(n).is_ok();
                    ctx.request_repaint();
                    heard
                });
            });
            if done.is_err() {
                tracing::error!("Uninstall: the start failed: a panic");
            }
            // The page sees that it is over.
            drop(tell);
            ctx.request_repaint();
        };
        let thread = std::thread::Builder::new().name("mcl-uninstall".into());
        if let Err(e) = thread.spawn(work) {
            tracing::error!("Uninstall: no thread for the start: {e}");
            self.at = At::Said(FAILED.into());
            return;
        }
        self.going.retain(|g| g.news.is_some());
        self.going.push(Going {
            name,
            program,
            installer,
            news: Some(news),
            last: None,
            left: false,
        });
    }

    /// What is said beside the list: the newest, and in short what became of the ones before it.
    /// `another`: whether the list has another program of the same name.
    pub fn says(&self, another: &dyn Fn(&Program) -> bool) -> Option<String> {
        /// There is room for no more, in the smallest window either.
        const BEFORE: usize = 2;
        let mut going = self.going.iter().rev();
        let newest = match &self.at {
            At::Nothing | At::Asking(..) => going.next().map(|g| g.says(another)),
            At::Looking(..) => Some("Looking up its uninstaller…".into()),
            At::Said(s) => Some(s.clone()),
        };
        let before = going.take(BEFORE).map(Going::in_short);
        let all: Vec<_> = newest.into_iter().chain(before).collect();
        (!all.is_empty()).then(|| all.join(" "))
    }

    /// A state for a picture: as if it had come this far with `p`.
    pub fn made_up(&mut self, which: &str, p: &Program) {
        let start = demo::start(which, p);
        let closed = |listed, code| News::Closed {
            listed,
            code: Some(code),
        };
        let last = match which {
            _ if which.starts_with("ask") => {
                let program = match which {
                    "ask-hostile" => demo::hostile(p),
                    "ask-most" => Program {
                        whose: Some("for everyone on this computer"),
                        ..p.clone()
                    },
                    _ => p.clone(),
                };
                self.at = At::Asking(Asked::new(Question { program, start }));
                if matches!(which, "ask-left" | "ask-most") {
                    let left = |name| Going::made_up(name, None, Some(News::Open), true);
                    self.going = vec![left("Example Writer")];
                }
                return;
            }
            "cant" => {
                self.at = At::Said(Cant::Several.why().into());
                return;
            }
            "silent" => {
                self.at = At::Said(Cant::Silent.why().into());
                return;
            }
            "cant-raised" => {
                self.at = At::Said(Cant::RaisedArgument.why().into());
                return;
            }
            "open" | "left" => News::Open,
            "open-gone" | "left-gone" => News::Gone,
            "gone" | "another" => closed(Some(false), 0),
            "busy" => closed(Some(true), 1618),
            "still" => closed(Some(true), 0),
            "unknown" => closed(None, 0),
            "unseen" => News::Closed {
                listed: Some(true),
                code: None,
            },
            "second" => News::Open,
            "refused" => News::Not(Not::Refused),
            _ => return,
        };
        self.at = At::Nothing;
        let product = match which {
            "busy" => Some("x"),
            _ => start.product.as_deref(),
        };
        self.going = vec![Going::made_up(
            &p.name,
            product,
            Some(last),
            which.starts_with("left"),
        )];
        if which == "another" {
            let mut gone = p.clone();
            gone.at.1.push_str(" older");
            self.going[0].program = Some(gone);
        }
        if which == "second" {
            let first = Going {
                name: "Example Writer".into(),
                program: None,
                installer: false,
                news: None,
                last: Some(closed(Some(true), 0)),
                left: false,
            };
            self.going.insert(0, first);
        }
    }
}

const LATE: &str = "Nothing was started: Windows didn't answer in time. Try again.";
const FAILED: &str = "Nothing was started: Mister Cleaner had an error. Its log says more.";

/// The question's words. That it can't be undone and what is started come first and stay in sight while
/// the rest scrolls; no program writes them, the command is worked out from the entry. Everything a program wrote about itself
/// stands after a label of ours, on one line that is cut, so it can neither push the command away
/// nor pass for one of our own lines.
struct Told {
    command: String,
    /// What a program wrote: our label, and its words.
    rows: Vec<(&'static str, String)>,
    ours: Vec<String>,
    /// All that stays was drawn where it can be seen: [`NO_WAY_BACK`] and the command.
    readable: bool,
}

const NO_WAY_BACK: &str =
    "Mister Cleaner can't undo this. To have the program back, install it again.";
const STARTED: &str = "This is started:";
/// Said in place of the rest when the window is too low for the command.
const TOO_LOW: &str = "The window is too small to show the whole command. Make it larger to go on.";
/// Where what a program wrote begins, right of the label.
const LABEL: f32 = 104.0;
/// The most of it that is measured and read out.
const MOST_WRITTEN: usize = 100;

impl Told {
    /// `left`: the uninstallers that aren't waited for and may still be open.
    fn new(q: &Question, raised: bool, left: &[&str]) -> Told {
        let p = &q.program;
        let written = |s: &str| match s.char_indices().nth(MOST_WRITTEN) {
            Some((at, _)) => format!("{}…", s[..at].trim_end()),
            None => s.to_string(),
        };
        let mut rows = vec![("Program:", written(&p.name))];
        if let Some(known) = &q.start.product {
            rows.push(("Windows Installer:", written(known)));
        }
        let publisher = p.publisher.as_deref();
        rows.push(("Publisher:", written(publisher.unwrap_or("not named"))));
        if let Some(version) = &p.version {
            rows.push(("Version:", written(version)));
        }
        if let Some(whose) = p.whose {
            rows.push(("Installed:", whose.into()));
        }
        let rights = if raised {
            "Mister Cleaner runs as administrator, so the uninstaller gets those rights too, \
             without another question from Windows."
        } else {
            "If the uninstaller needs administrator rights, Windows may ask you for them."
        };
        let what = match q.start.product {
            Some(_) => "This is Windows' own installer, opened for this program.",
            None => "This is what the program's entry names as its uninstaller.",
        };
        let other = match left {
            [] => None,
            [one] => Some(format!(
                "The uninstaller of {one} may still be open. Two at once can get in each other's way."
            )),
            more => Some(format!(
                "{} other uninstallers may still be open. Several at once can get in each other's way.",
                more.len()
            )),
        };
        let ours = [
            Some(format!(
                "{what} It may begin to remove at once, without another question. It decides \
                     what it removes, and that may include your settings and files in the program."
            )),
            other,
            Some(rights.into()),
        ];
        Told {
            command: q.start.command(),
            rows,
            ours: ours.into_iter().flatten().collect(),
            readable: false,
        }
    }

    /// All of it, for a screen reader.
    fn said(&self) -> String {
        let mut all = vec![NO_WAY_BACK.into(), format!("{STARTED} {}", self.command)];
        all.extend(self.rows.iter().map(|(label, s)| format!("{label} {s}")));
        all.extend(self.ours.iter().cloned());
        all.join("\n")
    }

    fn broken(ui: &Ui, s: &str, width: f32) -> Vec<String> {
        lines(s, |s| text::width(ui, s, UI) <= width)
    }

    /// How high the part that stays is: no way back, and the command under its heading.
    fn top(&self, ui: &Ui, width: f32) -> f32 {
        let undo = Self::broken(ui, NO_WAY_BACK, width).len();
        let lines = Self::broken(ui, &self.command, width).len();
        undo as f32 * LINE + UNDER + (1 + lines) as f32 * LINE + UNDER
    }
}

impl Words for Told {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let ours = self.ours.iter();
        let ours = ours.map(|s| Self::broken(ui, s, width).len() as f32 * LINE + UNDER);
        self.top(ui, width) + self.rows.len() as f32 * LINE + UNDER + ours.sum::<f32>()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let bg = t.content_bg;
        let view = ui.clip_rect();
        let id = ui.scope_id();
        let node = |ui: &Ui, n: usize, y: f32, lines: usize, said: &str| {
            let size = vec2(at.width(), lines as f32 * LINE);
            let place = Rect::from_min_size(pos2(at.min.x, y), size);
            dialog::paragraph(ui, id.with(("said", n)), place, said);
        };
        let undo = Self::broken(ui, NO_WAY_BACK, at.width());
        let command = Self::broken(ui, &self.command, at.width());
        let top = self.top(ui, at.width());
        // Two lines of the rest have to be in sight as well.
        self.readable = top + 2.0 * LINE <= view.height();

        node(ui, 0, view.min.y, undo.len(), NO_WAY_BACK);
        for (n, line) in undo.iter().enumerate() {
            let y = view.min.y + n as f32 * LINE;
            text::draw(ui, pos2(at.min.x, y), line, UI, t.text, bg);
        }
        let started = view.min.y + undo.len() as f32 * LINE + UNDER;
        let said = format!("{STARTED} {}", self.command);
        node(ui, 1, started, 1 + command.len(), &said);
        text::draw(ui, pos2(at.min.x, started), STARTED, UI_BOLD, t.text, bg);
        for (n, line) in command.iter().enumerate() {
            let y = started + (n + 1) as f32 * LINE;
            text::draw(ui, pos2(at.min.x, y), line, UI, t.text, bg);
        }
        if !self.readable {
            // Over the last lines of what is in sight.
            let said = Self::broken(ui, TOO_LOW, at.width());
            let high = said.len() as f32 * LINE + 4.0;
            let place = Rect::from_min_max(pos2(view.min.x, view.max.y - high), view.max);
            ui.painter().rect_filled(place, 0.0, bg);
            node(ui, 2, place.min.y, said.len(), TOO_LOW);
            for (n, line) in said.iter().enumerate() {
                let y = place.min.y + 4.0 + n as f32 * LINE;
                text::draw(ui, pos2(at.min.x, y), line, UI_BOLD, t.text, bg);
            }
            return None;
        }

        // The rest scrolls under it.
        let rest = Rect::from_min_max(pos2(view.min.x, view.min.y + top), view.max);
        ui.set_clip_rect(rest);
        let mut y = at.min.y + top;
        for (n, (label, s)) in self.rows.iter().enumerate() {
            node(ui, 2 + n, y, 1, &format!("{label} {s}"));
            text::draw(ui, pos2(at.min.x, y), label, UI, t.text_dim, bg);
            let (short, _) = fit(ui, s, at.width() - LABEL);
            text::draw(ui, pos2(at.min.x + LABEL, y), &short, UI, t.text, bg);
            y += LINE;
        }
        y += UNDER;
        for (n, s) in self.ours.iter().enumerate() {
            let broken = Self::broken(ui, s, at.width());
            node(ui, 2 + self.rows.len() + n, y, broken.len(), s);
            for line in broken {
                text::draw(ui, pos2(at.min.x, y), &line, UI, t.text, bg);
                y += LINE;
            }
            y += UNDER;
        }
        None
    }
}

/// How many characters of a name fit beside the list, and of one before the newest.
const NAME: usize = 40;
const NAME_BEFORE: usize = 20;

/// A name in `most` characters.
fn short(name: &str, most: usize) -> String {
    if name.chars().count() <= most {
        return name.into();
    }
    let cut: String = name.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

impl Going {
    /// For a picture. Made-up news never end: nobody is left who could tell more.
    fn made_up(name: &str, product: Option<&str>, last: Option<News>, left: bool) -> Going {
        let (tell, news) = mpsc::channel();
        std::mem::forget(tell);
        Going {
            name: short(name, NAME),
            program: None,
            installer: product.is_some(),
            news: Some(news),
            last,
            left,
        }
    }

    /// Whether another one has to wait: until this one has closed, wasn't started, or the person
    /// doesn't wait for it.
    fn is_open(&self) -> bool {
        !self.left && self.may_be_open()
    }

    /// Whether nothing was told yet of its end.
    fn may_be_open(&self) -> bool {
        self.news.is_some() && matches!(self.last, None | Some(News::Open | News::Gone))
    }

    /// Takes in what was told. True when the list may have changed.
    fn hear(&mut self) -> bool {
        let mut changed = false;
        while let Some(news) = &self.news {
            match news.try_recv() {
                Ok(News::Looking) => {}
                Ok(n) => {
                    // Open again after it was gone: its program is back.
                    changed |= matches!(n, News::Closed { .. } | News::Gone)
                        || (n == News::Open && self.last == Some(News::Gone));
                    self.last = Some(n);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    // It was started, and nobody tells any more what became of it.
                    changed |= matches!(self.last, Some(News::Open | News::Gone));
                    self.news = None;
                }
            }
        }
        changed
    }

    /// Whether Windows' installer said that the end needs a restart.
    fn restarts(&self) -> bool {
        const RESTARTS: [u32; 2] = [1641, 3010];
        let Some(News::Closed { code, .. }) = self.last else {
            return false;
        };
        self.installer && code.is_some_and(|c| RESTARTS.contains(&c))
    }

    /// [`Going::says`] beside the news of a newer one. That it may still be open is said by the
    /// question before the next start.
    fn in_short(&self) -> String {
        let name = short(&self.name, NAME_BEFORE);
        match self.last {
            _ if self.restarts() => format!("Windows has to restart to finish {name}."),
            Some(News::Gone)
            | Some(News::Closed {
                listed: Some(false),
                ..
            }) => format!("{name} is no longer in the list."),
            Some(News::Closed {
                listed: Some(true), ..
            }) => format!("{name} is still in the list."),
            Some(News::Not(_)) => format!("The uninstaller of {name} wasn't started."),
            None | Some(News::Open) if self.news.is_some() => {
                format!("The uninstaller of {name} may still be open.")
            }
            _ => format!("{name} may still be installed."),
        }
    }

    fn says(&self, another: &dyn Fn(&Program) -> bool) -> String {
        /// What Windows' installer closes with.
        const CANCELLED: u32 = 1602;
        const BUSY: u32 = 1618;
        let name = &self.name;
        // An update may write itself under a new key: its name stays in the list.
        let another = self.program.as_ref().is_some_and(another);
        let entry = if another { "This entry of " } else { "" };
        let (listed, code) = match self.last {
            None | Some(News::Open) if self.left && self.news.is_some() => {
                return format!(
                    "Mister Cleaner no longer waits for the uninstaller of {name}. It may still be \
                     open."
                );
            }
            Some(News::Gone) if self.news.is_none() => (Some(false), None),
            Some(News::Gone) if self.left => {
                return format!(
                    "{entry}{name} is no longer in the list. Mister Cleaner no longer waits for its \
                     uninstaller, which may still be open."
                );
            }
            Some(News::Gone) => {
                return format!(
                    "{entry}{name} is no longer in the list, but its uninstaller is still open. \
                     Finish it in its window. If you find none, don't wait for it."
                );
            }
            None if self.news.is_some() => {
                return format!(
                    "Starting the uninstaller of {name}. Windows may ask for your permission."
                );
            }
            None | Some(News::Looking) => {
                return format!("Whether the uninstaller of {name} was started isn't known.");
            }
            Some(News::Open) if self.news.is_some() => {
                // Windows may keep its window behind others, or as a button on the taskbar only.
                return format!(
                    "The uninstaller of {name} is open. Follow its window. If you don't see it, look \
                     on the taskbar."
                );
            }
            Some(News::Open) => (None, None),
            Some(News::Not(Not::Closed)) => {
                return "Nothing was started: this Mister Cleaner doesn't start uninstallers yet."
                    .into();
            }
            Some(News::Not(Not::Refused)) => {
                return format!(
                    "The uninstaller of {name} wasn't started: Windows didn't get your permission."
                );
            }
            Some(News::Not(Not::Cant(why))) => {
                return format!("Nothing was started. {}", why.why());
            }
            Some(News::Not(Not::Failed(code))) => {
                return format!("The uninstaller of {name} didn't start. Windows' error: {code}.");
            }
            Some(News::Closed { listed, code }) => (listed, code),
        };
        let said = code.filter(|_| self.installer);
        let restart = self.restarts();
        match (listed, said) {
            (Some(false), _) if restart => format!(
                "{entry}{name} is no longer in the list. Windows has to restart to finish uninstalling it."
            ),
            (Some(false), _) if another => format!(
                "This entry of {name} is no longer in the list. Another one of that name is: it may \
                 be a newer version."
            ),
            (Some(false), _) => format!("{name} is no longer in the list."),
            (Some(true), _) if restart => {
                format!("Windows has to restart to finish uninstalling {name}.")
            }
            (Some(true), Some(CANCELLED)) => {
                format!("Uninstalling {name} was cancelled. It is still in the list.")
            }
            (Some(true), Some(BUSY)) => format!(
                "{name} is still in the list: Windows' installer is busy with another program. Try \
                 again when that has finished. If it doesn't finish, restart Windows first."
            ),
            (Some(true), _) if code.is_none() => format!(
                "The uninstaller of {name} was started. Mister Cleaner can't see whether it has \
                 finished. The program is still in the list."
            ),
            (Some(true), _) => format!(
                "The uninstaller has closed, and {name} is still in the list. It may have been \
                 cancelled, or it may still be working."
            ),
            (None, _) if code.is_none() => format!(
                "The uninstaller of {name} was started. Mister Cleaner can't see whether it has \
                 finished, so the list is read again."
            ),
            (None, _) => format!(
                "The uninstaller has closed. Whether {name} is still installed isn't known: its \
                 entry couldn't be read."
            ),
        }
    }
}

#[cfg(test)]
mod tests;
