//! Who really cleans (#19): the [`Cleaner`] over the change engine. The page orders, a thread of its own
//! works, and every number the page gets comes from the engine's preview or report.
//!
//! - [`look`]: Analyze, which programs run, the plan and the engine's preview of it. Nothing is changed.
//!   The preview is kept under the look's number.
//! - [`run`]: makes that very preview, once. A file that isn't as the preview saw it any more stays; what
//!   belongs together, and what belongs to a program, is looked at once more right before it moves.
//! - [`past`]: the earlier cleans, their undo, and deleting what they keep.
//!
//! The engine is opened for each order and closed after it, so another page can have it in between. It is
//! opened through its one door only (`own_changes/door.rs`), which every order asks anew whether cleaning
//! is closed: while [`crate::abilities::CLEAN`] is off, no build people get comes past it.

mod look;
mod past;
mod run;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};

use mcl_changes::{RunProgress, System};
use mcl_cleaners::Item;

use super::account::Account;
use super::clean::{Cleaner, CutFile, Failed, File, How, News, Of, Progress};
use super::plan::{self, CleanPlan, NotPlanned, places};
use super::task::Selected;
use crate::own_changes::Act;
use crate::own_changes::door::{Failure, Own, Refused};
use crate::win32::running::Process;

/// The way to the engine, and what is asked of this PC beside the files: tests have a folder of their own
/// for all of it.
pub trait Way: Send + 'static {
    type S: System;
    /// The engine, for one order.
    fn open(&self, act: Act, places: &Places) -> Result<Own<Self::S>, Failure>;
    /// Whether kept files may be deleted for good here.
    fn deletes(&self) -> bool;
    /// Whether there is a journal already: only to read, none is made.
    fn any(&self) -> bool;
    /// Whose files these are.
    fn account(&self) -> Account;
    /// The folders of the person's own things, each with its name: none where Windows doesn't say.
    fn personal(&self) -> Vec<(&'static str, Option<PathBuf>)>;
    fn running(&self) -> io::Result<Vec<Process>>;
    /// The plan. Tests also have the one as it is once databases go.
    fn plan(&self, ask: &plan::Ask) -> Result<CleanPlan, NotPlanned> {
        plan::plan(ask)
    }
    /// The drive the journal is on: "C:".
    fn drive(&self) -> String;
}

/// Where the engine may take files from, and where never.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub places: Vec<PathBuf>,
    pub personal: Vec<PathBuf>,
    /// Mister Cleaner's own folders, as the plan met them.
    pub own: Vec<PathBuf>,
}

/// Where apps of Windows keep a person's notes, letters and texts that were never saved: below these folders
/// of the account. Never cleaned, whatever a definition says and whether the app runs or not. The definitions'
/// own sorting leaves them out too (`crates/cleaners/kinds`); this holds when one of those is wrong.
/// From: learn.microsoft.com/answers/questions/3873612 (Notepad), /answers/a/7607107 (Sticky Notes),
/// /troubleshoot/microsoft-365-apps/word/recover-lost-unsaved-corrupted-document (Office).
const NEVER_SAVED: [(&str, &str); 9] = [
    (
        "LocalAppData",
        r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\TabState",
    ),
    (
        "LocalAppData",
        r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\WindowState",
    ),
    (
        "LocalAppData",
        r"Packages\Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe\LocalState",
    ),
    (
        "LocalAppData",
        r"Packages\Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe\LocalState",
    ),
    // Snips and recordings of the screen, until they are saved.
    (
        "LocalAppData",
        r"Packages\Microsoft.ScreenSketch_8wekyb3d8bbwe\TempState",
    ),
    (
        "LocalAppData",
        r"Packages\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\TempState",
    ),
    ("LocalAppData", r"Comms\UnistoreDB"),
    ("LocalAppData", r"Microsoft\Office\UnsavedFiles"),
    ("AppData", r"Microsoft\Sticky Notes"),
];

/// The same where the place has a changing name, as it is on the disk now: what PowerShell's script editor
/// saves by itself, in each version's folder (its `user.config` beside it isn't held), and the texts Word
/// recovers, each file by itself and not Word's folder.
fn never_saved_now(account: &Account) -> io::Result<Vec<PathBuf>> {
    let of = |name: &str, below: &str| {
        let folders = account.env.get(name).into_iter().flatten();
        let all: Vec<PathBuf> = folders.map(|f| PathBuf::from(f).join(below)).collect();
        all
    };
    let mut out = Vec::new();
    for company in of("LocalAppData", "Microsoft_Corporation") {
        for program in inside(&company)? {
            let name = program.file_name().unwrap_or_default().to_string_lossy();
            if name.to_lowercase().starts_with("powershell_ise.exe_") {
                for version in inside(&program)? {
                    out.extend(["AutoSaveFiles", "AutoSaveInformation"].map(|f| version.join(f)));
                }
            }
        }
    }
    let texts = |path: &PathBuf| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("asd"))
    };
    for word in of("AppData", r"Microsoft\Word") {
        for path in inside(&word)? {
            // Newer ones have a folder for each document.
            out.extend(inside(&path)?.into_iter().filter(texts));
            out.extend(Some(path).filter(texts));
        }
    }
    Ok(out)
}

/// What a folder has; nothing if it is none, or isn't there.
fn inside(folder: &Path) -> io::Result<Vec<PathBuf>> {
    match std::fs::read_dir(folder) {
        Ok(all) => all.map(|e| e.map(|e| e.path())).collect(),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(Vec::new())
        }
        Err(e) => Err(e),
    }
}

impl Places {
    /// The account's. An error names the folder that Windows doesn't tell: it couldn't be left alone.
    fn of(
        account: &Account,
        personal: Vec<(&'static str, Option<PathBuf>)>,
    ) -> Result<Places, Failed> {
        let mut all = Vec::new();
        for (name, path) in personal {
            all.push(path.ok_or_else(|| Failed::Folder(name.into()))?);
        }
        // Moved ones, as Explorer has them.
        for name in ["Documents", "Music", "Pictures", "Video"] {
            let named = account.env.get(name).into_iter().flatten();
            all.extend(named.map(PathBuf::from));
        }
        for (name, below) in NEVER_SAVED {
            let folders = account.env.get(name).into_iter().flatten();
            all.extend(folders.map(|folder| PathBuf::from(folder).join(below)));
        }
        all.extend(never_saved_now(account).map_err(|e| {
            tracing::warn!("cleaning: where apps keep texts never saved can't be read: {e}");
            Failed::Inside
        })?);
        Ok(Places {
            places: places::persons(&account.env),
            personal: all,
            own: Vec::new(),
        })
    }
}

/// This PC, by the door.
#[cfg(not(test))]
pub struct Here;

#[cfg(not(test))]
impl Way for Here {
    type S = crate::win32::changes::Win32System;

    fn open(&self, act: Act, places: &Places) -> Result<Own<Self::S>, Failure> {
        let Places {
            places,
            personal,
            own,
        } = places.clone();
        let (engine, recovery) = crate::own_changes::door::here_in(act, places, personal, &own)?;
        if !recovery.found.is_empty() {
            let found = recovery.found.len();
            tracing::info!("cleaning: {found} changes that a crash had cut were settled");
        }
        Ok(engine)
    }

    fn deletes(&self) -> bool {
        crate::own_changes::closed(Act::DeleteCleans).is_none()
    }

    fn any(&self) -> bool {
        crate::own_changes::any()
    }

    fn account(&self) -> Account {
        Account::current()
    }

    fn personal(&self) -> Vec<(&'static str, Option<PathBuf>)> {
        crate::win32::personal_folders()
    }

    fn running(&self) -> io::Result<Vec<Process>> {
        crate::win32::running::processes()
    }

    fn drive(&self) -> String {
        let folder = crate::own_places::person_changes_dir();
        let folder = folder.map(|f| f.display().to_string()).unwrap_or_default();
        match folder.get(..2).filter(|d| d.ends_with(':')) {
            Some(drive) => drive.to_uppercase(),
            None => "the drive with your profile".into(),
        }
    }
}

enum Order {
    Look(Vec<Selected>),
    Clean(u64, How),
    Undo(Vec<u64>),
    Delete(Vec<u64>),
    Anyway,
    Past,
    Files(Of),
}

impl Order {
    /// It changes something: when it fails on the way, nobody may say that nothing was.
    fn changes(&self) -> bool {
        matches!(self, Order::Clean(..) | Order::Undo(_) | Order::Delete(_))
    }
}

/// The order being worked on.
struct At {
    order: u64,
    run: Arc<RunProgress>,
    analyze: Arc<mcl_cleaners::Progress>,
    /// What the parts before this one had, and what all have together; 0: not known yet.
    before: u64,
    all: u64,
    /// The items in their order, each with the count it ends at.
    items: Arc<Vec<(u64, String)>>,
    stopped: bool,
}

/// What the page and the thread both see.
#[derive(Default)]
struct Shared {
    at: Option<At>,
    /// Stopped before they were begun.
    stopped: HashSet<u64>,
}

type Both = Arc<Mutex<Shared>>;

fn lock(both: &Both) -> MutexGuard<'_, Shared> {
    both.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops this order where it is, or before it begins.
fn stop(both: &Both, order: u64) {
    let mut shared = lock(both);
    match &mut shared.at {
        Some(at) if at.order == order => {
            at.stopped = true;
            at.run.stop();
            at.analyze.cancel();
        }
        _ => {
            shared.stopped.insert(order);
        }
    }
}

/// The order's own hold on what the page sees of it. Nothing is seen of it once it is dropped.
struct Work {
    both: Both,
}

impl Work {
    fn begin(both: &Both, order: u64) -> Work {
        let mut shared = lock(both);
        let stopped = shared.stopped.remove(&order);
        let at = At {
            order,
            run: RunProgress::new(),
            analyze: mcl_cleaners::Progress::new(),
            before: 0,
            all: 0,
            items: Arc::default(),
            stopped,
        };
        if stopped {
            at.run.stop();
            at.analyze.cancel();
        }
        shared.at = Some(at);
        Work { both: both.clone() }
    }

    fn with<T>(&self, f: impl FnOnce(&mut At) -> T) -> T {
        f(lock(&self.both).at.as_mut().expect("the order under way"))
    }

    fn run(&self) -> Arc<RunProgress> {
        self.with(|at| at.run.clone())
    }

    fn analyze(&self) -> Arc<mcl_cleaners::Progress> {
        self.with(|at| at.analyze.clone())
    }

    fn stopped(&self) -> bool {
        self.with(|at| at.stopped)
    }

    /// Goes on with the next part of the order, which counts from 0: after `before` of `all`.
    fn part(&self, before: u64, all: u64) -> Arc<RunProgress> {
        self.with(|at| {
            at.run = RunProgress::new();
            if at.stopped {
                at.run.stop();
            }
            (at.before, at.all) = (before, all);
            at.run.clone()
        })
    }

    fn items(&self, items: Vec<(u64, String)>) {
        self.with(|at| at.items = Arc::new(items));
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        lock(&self.both).at = None;
    }
}

/// The page's side.
pub struct Real {
    orders: Sender<(u64, Order)>,
    news: Receiver<(u64, News)>,
    /// Orders that nobody was there to take.
    unheard: Vec<(u64, News)>,
    /// The orders that aren't answered yet, and whether they change something.
    open: Vec<(u64, bool)>,
    both: Both,
}

impl Real {
    /// `wake` is called after each answer.
    pub fn start<W: Way>(
        way: W,
        defs: impl Fn() -> &'static [Item] + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Real {
        let (orders, ordered) = mpsc::channel::<(u64, Order)>();
        let (tell, news) = mpsc::channel();
        let both = Both::default();
        let shared = both.clone();
        let work = move || {
            crate::win32::quiet_thread_errors();
            let mut mind = Mind {
                way,
                defs: Box::new(defs),
                look: None,
                last: Vec::new(),
            };
            while let Ok((n, order)) = ordered.recv() {
                let changes = order.changes();
                let answer = crate::caught::catch(|| {
                    let work = Work::begin(&shared, n);
                    mind.answer(n, order, &work)
                });
                let answer = answer.unwrap_or_else(|panic| {
                    let why = crate::caught::text(&*panic);
                    tracing::error!("cleaning: a panic: {why}");
                    mind.look = None;
                    Some(ended(changes, Failed::Inside))
                });
                if let Some(news) = answer {
                    // Nobody listens any more once the page is gone.
                    let _ = tell.send((n, news));
                    wake();
                }
            }
        };
        let thread = std::thread::Builder::new().name("mcl-clean".into());
        if let Err(e) = thread.spawn(work) {
            tracing::error!("cleaning: no thread: {e}");
        }
        Real {
            orders,
            news,
            unheard: Vec::new(),
            open: Vec::new(),
            both,
        }
    }

    fn order(&mut self, n: u64, order: Order) {
        let changes = order.changes();
        match self.orders.send((n, order)) {
            Ok(()) => self.open.push((n, changes)),
            // It never began.
            Err(_) => self.unheard.push((n, News::Failed(Failed::Inside))),
        }
    }
}

/// An order that ended without its answer.
fn ended(changes: bool, why: Failed) -> News {
    match changes {
        true => News::Unfinished(why),
        false => News::Failed(why),
    }
}

impl Cleaner for Real {
    fn look(&mut self, order: u64, items: Vec<Selected>) {
        self.order(order, Order::Look(items));
    }

    fn clean(&mut self, order: u64, look: u64, how: How) {
        self.order(order, Order::Clean(look, how));
    }

    fn stop(&mut self, order: u64) {
        // One that was answered already has nothing to stop.
        if self.open.iter().any(|(n, _)| *n == order) {
            stop(&self.both, order);
        }
    }

    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        self.order(order, Order::Undo(cleans));
    }

    fn put_back_anyway(&mut self, order: u64, _: Vec<CutFile>) {
        self.order(order, Order::Anyway);
    }

    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>) {
        self.order(order, Order::Delete(cleans));
    }

    fn ask_past(&mut self, order: u64) {
        self.order(order, Order::Past);
    }

    fn ask_files(&mut self, order: u64, of: Of) {
        self.order(order, Order::Files(of));
    }

    fn progress(&self) -> Option<Progress> {
        let shared = lock(&self.both);
        let at = shared.at.as_ref()?;
        let (done, of) = at.run.counted();
        if of == 0 && at.all == 0 {
            return None;
        }
        let done = done as u64;
        let item = at.items.iter().find(|(end, _)| done < *end);
        let part = Progress {
            done,
            of: of as u64,
            item: item.map(|(_, label)| label.clone()),
        };
        Some(match at.all {
            0 => part,
            all => part.within(at.before, all),
        })
    }

    fn news(&mut self) -> Option<(u64, News)> {
        if let Some(news) = self.unheard.pop() {
            return Some(news);
        }
        match self.news.try_recv() {
            Ok((n, news)) => {
                // Those before it were stopped looks, of which nothing is told.
                self.open.retain(|(open, _)| *open > n);
                lock(&self.both).stopped.retain(|open| *open > n);
                Some((n, news))
            }
            Err(TryRecvError::Empty) => None,
            // The thread is gone: whatever it was at has no other answer.
            Err(TryRecvError::Disconnected) => {
                let (n, changes) = (!self.open.is_empty()).then(|| self.open.remove(0))?;
                Some((n, ended(changes, Failed::Inside)))
            }
        }
    }
}

/// The thread's side.
struct Mind<W> {
    way: W,
    defs: Box<dyn Fn() -> &'static [Item] + Send>,
    /// The last look, until it is cleaned.
    look: Option<look::Kept>,
    /// The files of the last clean's items.
    last: Vec<Vec<File>>,
}

/// Why an order ends without its own answer.
enum Ends {
    /// Nothing was changed.
    Failed(Failed),
    Unfinished(Failed),
    /// A look that was stopped: nothing is told of it.
    Silent,
}

impl From<Failed> for Ends {
    fn from(why: Failed) -> Ends {
        Ends::Failed(why)
    }
}

impl<W: Way> Mind<W> {
    fn answer(&mut self, n: u64, order: Order, work: &Work) -> Option<News> {
        let answer = match order {
            Order::Look(items) => self.look(n, &items, work).map(News::Looked),
            Order::Clean(look, how) => self.clean(look, how, work).map(News::Cleaned),
            Order::Undo(cleans) => self.undo(cleans, work).map(News::PutBack),
            Order::Delete(cleans) => self.delete(&cleans, work).map(News::Deleted),
            Order::Past => self.past().map(News::Past),
            Order::Files(of) => self.files(of).map(News::Files),
            // Off until the engine's side is built ([`super::clean::PUT_BACK_ANYWAY`]).
            Order::Anyway => Err(Failed::Inside.into()),
        };
        match answer {
            Ok(news) => Some(news),
            Err(Ends::Silent) => None,
            Err(Ends::Failed(why)) => Some(News::Failed(why)),
            Err(Ends::Unfinished(why)) => Some(News::Unfinished(why)),
        }
    }

    fn files(&self, of: Of) -> Result<Vec<File>, Ends> {
        let gone = || Failed::Inside.into();
        match of {
            Of::Look(n) => {
                let look = self.look.as_ref().filter(|l| l.number == n);
                look.map(look::Kept::files).ok_or_else(gone)
            }
            Of::Item(n) => self.last.get(n).cloned().ok_or_else(gone),
            Of::Clean(n) => self.files_of(n),
        }
    }

    /// The account, and where its files may be taken from.
    fn places(&self) -> Result<(Account, Places), Failed> {
        let account = self.way.account();
        // Its registry is made up, and the engine's is the real one.
        if !account.own {
            tracing::warn!("cleaning: not of a test profile");
            return Err(Failed::Inside);
        }
        let places = Places::of(&account, self.way.personal())?;
        Ok((account, places))
    }

    fn open(&self, act: Act, places: &Places) -> Result<Own<W::S>, Failed> {
        self.way.open(act, places).map_err(|why| self.told(why))
    }

    /// A failure as the page tells it. The log has the engine's own words, never a path.
    fn told(&self, why: Failure) -> Failed {
        use crate::own_changes::Closed;
        tracing::warn!("cleaning: {}", label(&why));
        match why {
            Failure::Refused(Refused::Busy) => Failed::OtherPage,
            Failure::Refused(Refused::Closed(Closed::Raised)) | Failure::Raised => Failed::Raised,
            Failure::Refused(Refused::Ending) => Failed::Ending,
            Failure::Refused(_) => Failed::Inside,
            Failure::InUse => Failed::Busy,
            Failure::FolderInUse(_) => Failed::InUse,
            Failure::Insecure(_) => Failed::Insecure("Mister Cleaner Changes".into()),
            Failure::Damaged(_) => Failed::Damaged,
            Failure::Newer(_) => Failed::NewerRecord,
            Failure::Full(_) => Failed::NoRoom(self.way.drive()),
            Failure::NoPlaces(_) => Failed::TooMany,
            Failure::Unwritten(_) => Failed::Unwritten,
            Failure::Other(_) => Failed::Inside,
        }
    }
}

/// A failure's name, for the log.
fn label(why: &Failure) -> &'static str {
    match why {
        Failure::Refused(Refused::Busy) => "another page is at work",
        Failure::Refused(Refused::Closed(_)) => "closed in this Mister Cleaner",
        Failure::Refused(Refused::NotAllowed) => "a change that no clean makes",
        Failure::Refused(Refused::NoThread) => "no thread",
        Failure::Refused(Refused::Ending) => "Mister Cleaner is closing",
        Failure::InUse => "another Mister Cleaner has the journal",
        Failure::FolderInUse(_) => "another program is in the journal's folder",
        Failure::Insecure(_) => "the journal's folder isn't safe",
        Failure::Damaged(_) => "the journal is damaged",
        Failure::Raised => "started as administrator",
        Failure::Full(_) => "the journal's drive is full",
        Failure::NoPlaces(_) => "the places for kept files were taken since",
        Failure::Unwritten(_) => "the journal can't be written",
        Failure::Newer(_) => "a newer Mister Cleaner wrote the journal",
        Failure::Other(_) => "the engine failed",
    }
}
