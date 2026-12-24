//! What a clean would do: from the ticked items to the engine's preview, and what the page is told of it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::SystemTime;

use mcl_changes::{Action, BatchKind, Change, Exclusions, Left, Preview, State};
use mcl_cleaners::{Item, ItemReport, Limits, Options, Target, fold_path, sets};

use super::super::clean::{Counts, Failed, Fate, File, Looked, OpenProgram, Planned, Why};
use super::super::contents::RealFiles;
use super::super::plan::{self, CleanPlan, NotPlanned, Stay, Step, Together};
use super::super::task::{Selected, definitions};
use super::{Ends, Mind, Places, Way, Work};
use crate::own_changes::Act;
use crate::win32::running::Process;

/// The batch's title in the journal.
const TITLE: &str = "Custom Clean";

/// The program an item belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Program {
    pub name: String,
    /// Its files' names, in small letters.
    exes: BTreeSet<String>,
}

impl Program {
    /// The program that these items have to be closed for; none when they have none.
    pub fn of<'a>(name: &str, items: impl IntoIterator<Item = &'a Item>) -> Option<Program> {
        let exes = items.into_iter().flat_map(|i| &i.close_first);
        let exes: BTreeSet<String> = exes.map(|exe| exe.to_lowercase()).collect();
        (!exes.is_empty()).then(|| Program {
            name: name.to_owned(),
            exes,
        })
    }

    /// Whether it runs, and then whether nothing of it shows a window.
    pub fn runs(&self, all: &[Process]) -> Option<bool> {
        let mine = |p: &&Process| self.exes.contains(&p.exe.to_lowercase());
        let mut windows = all.iter().filter(mine).map(|p| p.window).peekable();
        windows.peek()?;
        Some(!windows.any(|w| w))
    }
}

/// A ticked row that something can be done of.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub label: String,
    loses: Option<String>,
    pub program: Option<Program>,
    /// It ran at the look: nothing of the row is in the preview.
    pub open: Option<OpenProgram>,
    pub missing: Vec<&'static str>,
    /// What stays by the plan and the preview.
    pub left: Vec<(Why, u64)>,
    /// The same, file by file.
    pub stay: Vec<File>,
}

/// A look, as the clean that may follow has it.
pub(super) struct Kept {
    pub number: u64,
    pub rows: Vec<Row>,
    /// The row each change counts for, in their order.
    pub row_of: Vec<usize>,
    /// The other rows that name it too.
    pub also: Vec<Vec<usize>>,
    pub preview: Preview,
    /// The sets that files belong to, and for each change which of them.
    pub sets: Vec<Together>,
    pub set_of: Vec<Option<usize>>,
    /// The sets of which something stays: then all of it does.
    torn: Vec<bool>,
    /// The folders to remove that won't be empty by then. They are tried all the same.
    full: HashSet<u32>,
    pub places: Places,
    /// [`Looked::rest`] and [`Looked::databases`].
    pub rest: u64,
    pub databases: (u64, u64),
}

impl Kept {
    /// Everything that goes.
    pub fn files(&self) -> Vec<File> {
        let goes = self.preview.to_apply().filter(|i| !self.stays(i.seq));
        goes.map(|i| file(&i.change, &i.old, Fate::Goes)).collect()
    }

    /// Whether the look told of `seq` that it stays, though it is tried.
    pub fn stays(&self, seq: u32) -> bool {
        self.torn(seq) || self.full.contains(&seq)
    }

    /// Whether `seq` is of a set of which something stays.
    pub fn torn(&self, seq: u32) -> bool {
        self.set_of[at(seq)].is_some_and(|set| self.torn[set])
    }
}

/// The place of change `seq` in a list: the first has the number 1.
pub(super) fn at(seq: u32) -> usize {
    seq as usize - 1
}

/// A change's file, or registry entry.
pub(super) fn file(change: &Change, old: &State, fate: Fate) -> File {
    let bytes = match old {
        State::Path(Some(p)) => p.size,
        _ => 0,
    };
    let (path, registry) = match change {
        Change::DeleteValue { key, name } => (format!("{key}: {name}"), true),
        Change::DeleteKey { key } => (key.to_string(), true),
        other => {
            let path = other.path().map(|(path, _)| path.display().to_string());
            (path.unwrap_or_default(), false)
        }
    };
    File {
        path,
        registry,
        bytes,
        fate,
    }
}

/// Counts one change that goes.
pub(super) fn count(counts: &mut Counts, change: &Change, old: &State) {
    match change {
        Change::Clean { .. } => {
            counts.files += 1;
            if let State::Path(Some(p)) = old {
                counts.bytes += p.size;
            }
        }
        Change::RemoveEmptyFolder { .. } => counts.folders += 1,
        _ => counts.registry += 1,
    }
}

pub(super) fn add(left: &mut Vec<(Why, u64)>, why: Why, n: u64) {
    match left.iter_mut().find(|(w, _)| *w == why) {
        Some((_, all)) => *all += n,
        None => left.push((why, n)),
    }
}

/// The engine's word for why something stays, as the page has it.
pub(super) fn why(left: Left) -> Why {
    match left {
        Left::InUse => Why::InUse,
        Left::Excluded => Why::Excluded,
        Left::OtherDrive => Why::OtherDrive,
        Left::Changed => Why::Changed,
        Left::Gone => Why::Gone,
        Left::Denied => Why::Denied,
        Left::NotEmpty => Why::NotEmpty,
        Left::ReadOnly => Why::ReadOnly,
        Left::Cloud => Why::Cloud,
        Left::Recent => Why::Recent,
        Left::ItsSet => Why::Set,
        Left::Refused | Left::Needed => Why::Refused,
    }
}

/// The plan's. None for what the page tells in another way: databases, files of open programs, and what
/// is for the next clean.
fn plan_why(why: plan::Why) -> Option<Why> {
    Some(match why {
        plan::Why::Database | plan::Why::Open | plan::Why::NoRoom => return None,
        plan::Why::Own | plan::Why::Nobodys | plan::Why::NoFolder => Why::Refused,
        plan::Why::Gone => Why::Gone,
        plan::Why::Excluded => Why::Excluded,
        plan::Why::Recent => Why::Recent,
        plan::Why::Cloud => Why::Cloud,
        plan::Why::Unread => Why::Unread,
        plan::Why::Emptied => Why::ToEmpty,
        plan::Why::Restart => Why::Restart,
        plan::Why::Windows => Why::Rights,
        plan::Why::Holds => Why::NotEmpty,
        plan::Why::TooMany => Why::Set,
        plan::Why::Set(sets::Why::BrowserOpen | sets::Why::LockFile) => Why::InUse,
        plan::Why::Set(sets::Why::ReadOnly) => Why::ReadOnly,
        plan::Why::Set(sets::Why::CloudOnly) => Why::Cloud,
        plan::Why::Set(_) => Why::Set,
    })
}

/// What an edit inside a file would take away, which isn't built yet ([`ItemReport::in_file`]).
fn missing(report: &ItemReport) -> Vec<&'static str> {
    let mut all = Vec::new();
    for edit in &report.in_file {
        let command = edit.split(':').next().unwrap_or_default();
        let what = match command {
            "chrome.history" | "mozilla.url.history" => "the list of pages you visited",
            "chrome.favicons" | "mozilla.favicons" => "the pages' icons",
            "chrome.autofill" => "what you typed in forms",
            "chrome.keywords" => "the search engines you used",
            "chrome.databases_db" => "the list of sites that keep data",
            "cookie" => "the cookies themselves",
            "sqlite.vacuum" => "making its databases smaller",
            _ => "entries in its own files",
        };
        if !all.contains(&what) {
            all.push(what);
        }
    }
    all
}

/// "Google Chrome - Cookies" is "Google Chrome cookies"; of an application's own entry, its name alone.
fn loses(label: &str, own_group: bool) -> String {
    match label.split_once(" - ") {
        Some((group, name)) if own_group => {
            let mut name = name.chars();
            let first = name.next().map(|c| c.to_lowercase().to_string());
            format!("{group} {}{}", first.unwrap_or_default(), name.as_str())
        }
        Some((_, name)) => name.to_owned(),
        None => label.to_owned(),
    }
}

/// The rows' items, what Analyze said of them, and which rows name each.
struct Named {
    rows: Vec<Row>,
    /// The rows that name each item; the first is the one it counts for.
    of_item: Vec<Vec<usize>>,
}

impl Named {
    fn first(&self, item: usize) -> usize {
        self.of_item[item][0]
    }
}

impl<W: Way> Mind<W> {
    pub(super) fn look(
        &mut self,
        number: u64,
        selected: &[Selected],
        work: &Work,
    ) -> Result<Looked, Ends> {
        // Whatever comes of this one, the last is no longer what the page asks about.
        self.look = None;
        let (account, mut places) = self.places()?;
        let defs = (self.defs)();
        let known: HashSet<&str> = defs.iter().map(|d| d.id.as_str()).collect();
        // One that nothing can be done of yet has no part in it.
        let there = |s: &&Selected| s.defs.iter().any(|d| known.contains(d.as_str()));
        let selected: Vec<Selected> = selected.iter().filter(there).cloned().collect();
        let (items, _) = definitions(&selected, defs);
        let own = account.protected.as_ref().map_err(|why| {
            tracing::warn!("cleaning: Mister Cleaner's own folders aren't known: {why}");
            Failed::Inside
        })?;
        let options = Options {
            limits: Limits::default(),
            progress: Some(work.analyze()),
            now: None,
        };
        let analysis =
            mcl_cleaners::analyze(&items, &account.env, &*account.registry, own, &options);
        let analysis = analysis.map_err(|why| {
            tracing::warn!("cleaning: Analyze didn't run: {why}");
            Failed::Inside
        })?;
        if work.stopped() {
            return Err(Ends::Silent);
        }
        // Asked once: the plan and the page have the same list.
        let running = self.running()?;
        let mut named = Named {
            rows: Vec::new(),
            of_item: vec![Vec::new(); items.len()],
        };
        for (n, s) in selected.iter().enumerate() {
            let mine: Vec<usize> = (0..items.len())
                .filter(|i| s.defs.contains(&items[*i].id))
                .collect();
            for i in &mine {
                named.of_item[*i].push(n);
            }
            let first = mine.iter().find(|i| !items[**i].close_first.is_empty());
            let program = first
                .and_then(|i| Program::of(&items[*i].application, mine.iter().map(|i| items[*i])));
            let mut lacks = Vec::new();
            for what in mine.iter().flat_map(|i| missing(&analysis.items[*i])) {
                if !lacks.contains(&what) {
                    lacks.push(what);
                }
            }
            let own_group = !s.defs.iter().all(|d| d.starts_with("winapp2/"));
            named.rows.push(Row {
                label: s.label.clone(),
                loses: (mine.iter().any(|i| items[*i].loses().is_some()))
                    .then(|| loses(&s.label, own_group)),
                open: program.as_ref().and_then(|p| {
                    let background = p.runs(&running)?;
                    Some(OpenProgram::new(&p.name, background))
                }),
                program,
                missing: lacks,
                left: Vec::new(),
                stay: Vec::new(),
            });
        }
        let open: HashSet<usize> = (0..items.len())
            .filter(|i| {
                named.of_item[*i]
                    .iter()
                    .any(|r| named.rows[*r].open.is_some())
            })
            .collect();

        let (room, held) = self.open(Act::Clean, &places)?.places();
        let stop = || work.stopped();
        let files = RealFiles { stop };
        let excluded = Exclusions::default();
        let made = self.way.plan(&plan::Ask {
            items: &items,
            analysis: &analysis,
            env: &account.env,
            registry: &*account.registry,
            open: &open,
            excluded: &excluded,
            contents: &files,
            cloud: &|path| files.in_cloud(path),
            changed: &|path| files.changed(path),
            room,
            stop: &stop,
            now: SystemTime::now(),
        });
        let made = made.map_err(|why| match why {
            NotPlanned::Stopped => Ends::Silent,
            why => {
                tracing::warn!("cleaning: no plan: {why:?}");
                Failed::Inside.into()
            }
        })?;
        places.own = made.own.clone();
        for (n, why) in &made.refused {
            // One that nobody has read is told with its files; of the other nothing is listed.
            if let plan::Refused::Exclusions(_) = why {
                let id = &items[*n].id;
                tracing::warn!("cleaning: {id}: what it leaves alone isn't known, so nothing goes");
            }
        }

        let engine = self.open(Act::Clean, &places)?;
        let changes = made.changes.iter().map(|s| s.change.clone()).collect();
        let preview = engine.preview_counted(TITLE, changes, excluded, &work.run());
        let preview = preview.map_err(|r| self.told(r.into()))?;
        drop(engine);
        let preview = preview.ok_or(Ends::Silent)?;
        let listed: HashSet<String> = analysis
            .items
            .iter()
            .flat_map(|i| &i.targets)
            .filter_map(|t| match t {
                Target::File { path, .. } => Some(fold_path(path)),
                _ => None,
            })
            .collect();
        let (kept, looked) = told(number, named, made, preview, places, held, &listed)?;
        if work.stopped() {
            return Err(Ends::Silent);
        }
        self.look = Some(kept);
        Ok(looked)
    }

    /// Which programs run now. When that can't be told, nothing is cleaned.
    pub(super) fn running(&self) -> Result<Vec<Process>, Failed> {
        self.way.running().map_err(|e| {
            tracing::warn!("cleaning: which programs run can't be told: {}", e.kind());
            Failed::Inside
        })
    }
}

/// The preview with what the plan says of its changes: what goes together, and what has to be old.
fn marked(
    mut preview: Preview,
    made: &CleanPlan,
    rows: &[Row],
    row_of: &[usize],
) -> Result<Preview, Failed> {
    if !apart(&made.sets, made.changes.len()) {
        tracing::error!("cleaning: the plan's sets overlap, so nothing goes");
        return Err(Failed::Inside);
    }
    preview = preview.made_by(BatchKind::Clean);
    let mut in_a_set = vec![false; made.changes.len()];
    for set in &made.sets {
        preview = preview.together(set.first, set.last);
        if set.database {
            preview = preview.known_database(set.first, set.last);
        }
        in_a_set[at(set.first)..=at(set.last)].fill(true);
    }
    // Each file and entry of a program is a set of one: the program is looked for again right before
    // each, as it can have been started since.
    for (n, row) in row_of.iter().enumerate() {
        if !in_a_set[n] && rows[*row].program.is_some() {
            preview = preview.together(n as u32 + 1, n as u32 + 1);
        }
    }
    let limit = |n: usize| made.changes.get(n).and_then(|s: &Step| s.older_than);
    let mut first = 0;
    for n in 1..=made.changes.len() {
        if n == made.changes.len() || limit(n) != limit(first) {
            if let Some(limit) = limit(first) {
                preview = preview.settled_before(first as u32 + 1, n as u32, limit);
            }
            first = n;
        }
    }
    Ok(preview)
}

/// Whether each set is of changes that there are, and no two share one: the engine doesn't refuse a set
/// inside another, and would ask of it in parts.
fn apart(sets: &[Together], changes: usize) -> bool {
    let mut taken = vec![false; changes];
    sets.iter().all(|set| {
        let own = (set.first as usize).checked_sub(1);
        let own = own.and_then(|first| taken.get_mut(first..set.last as usize));
        own.is_some_and(|own| {
            let free = !own.is_empty() && !own.contains(&true);
            own.fill(true);
            free
        })
    })
}

/// The folders to remove in which something is that doesn't go with this clean: a file that no item lists,
/// for one. One that can't be read isn't taken for full.
fn full(look: &Kept) -> HashSet<u32> {
    let mut going = HashSet::new();
    let mut full = HashSet::new();
    // The files first, then the folders, the deepest first.
    for item in look.preview.to_apply().filter(|i| !look.torn(i.seq)) {
        let Some((path, _)) = item.change.path() else {
            continue;
        };
        if let Change::RemoveEmptyFolder { .. } = item.change
            && let Ok(mut inside) = std::fs::read_dir(path)
            && inside.any(|e| e.is_ok_and(|e| !going.contains(&fold_path(&e.path()))))
        {
            full.insert(item.seq);
            continue;
        }
        going.insert(fold_path(path));
    }
    full
}

/// Counts what the preview takes, says why the rest stays, and keeps it all for the clean.
fn told(
    number: u64,
    named: Named,
    made: CleanPlan,
    preview: Preview,
    places: Places,
    held: usize,
    listed: &HashSet<String>,
) -> Result<(Kept, Looked), Failed> {
    let row_of: Vec<usize> = made.changes.iter().map(|s| named.first(s.item)).collect();
    let preview = marked(preview, &made, &named.rows, &row_of)?;
    let mut set_of = vec![None; made.changes.len()];
    for (n, set) in made.sets.iter().enumerate() {
        set_of[at(set.first)..=at(set.last)].fill(Some(n));
    }
    let databases = made.databases_stay();
    let databases = databases.map_or((0, 0), |d| (d.files as u64, d.bytes));
    let unfit = made.stays.iter().filter(|s| s.why == plan::Why::NoRoom);
    let rest = (made.waiting() + preview.rest() + unfit.count()) as u64;
    let mut whole: Vec<u32> = made.sets.iter().map(|s| s.last - s.first + 1).collect();
    for item in preview.to_apply() {
        if let Some(set) = set_of[at(item.seq)] {
            whole[set] -= 1;
        }
    }
    let of_item = named.of_item;
    let also = made.changes.iter().zip(&row_of).map(|(step, row)| {
        let rows = step.takers.iter().flat_map(|t| &of_item[*t]);
        let others: BTreeSet<usize> = rows.copied().filter(|r| r != row).collect();
        others.into_iter().collect()
    });
    let also = also.collect();
    let mut kept = Kept {
        number,
        rows: named.rows,
        row_of,
        also,
        preview,
        sets: made.sets,
        set_of,
        torn: whole.into_iter().map(|missing| missing > 0).collect(),
        full: HashSet::new(),
        places,
        rest,
        databases,
    };
    kept.full = full(&kept);
    let mut goes = vec![Counts::default(); kept.rows.len()];
    let (mut added, mut shared) = (vec![0; goes.len()], vec![0; goes.len()]);
    // What an open program keeps, by its row.
    let mut open: HashMap<usize, (u64, u64)> = HashMap::new();
    for Stay { item, target, why } in &made.stays {
        let (path, size, folder) = match target {
            Target::File { path, size, .. } => (path, *size, false),
            Target::Folder { path } => (path, 0, true),
            Target::RegistryValue { .. } | Target::RegistryKey { .. } => continue,
        };
        if *why == plan::Why::Open {
            let opened = of_item[*item]
                .iter()
                .find(|r| kept.rows[**r].open.is_some());
            let row = *opened.unwrap_or(&of_item[*item][0]);
            let of = open.entry(row).or_default();
            if !folder {
                *of = (of.0 + 1, of.1 + size);
            }
            let stays = shown(path, size, Why::InUse);
            kept.rows[row].stay.push(stays);
            continue;
        }
        let Some(why) = plan_why(*why) else {
            continue;
        };
        // A folder stays with what is in it; only that is said of folders.
        if folder && why != Why::NotEmpty {
            continue;
        }
        let row = &mut kept.rows[of_item[*item][0]];
        add(&mut row.left, why, 1);
        row.stay.push(shown(path, size, why));
    }
    for item in kept.preview.items() {
        // One that didn't fit isn't in there.
        let row = kept.row_of[at(item.seq)];
        let full = kept.full.contains(&item.seq);
        if item.action == Action::Apply && !kept.torn(item.seq) && !full {
            count(&mut goes[row], &item.change, &item.old);
            let Change::Clean { path, .. } = &item.change else {
                continue;
            };
            added[row] += u64::from(!listed.contains(&fold_path(path)));
            for other in &kept.also[at(item.seq)] {
                shared[*other] += 1;
            }
            continue;
        }
        let why = match (&item.action, item.left()) {
            _ if full => Why::NotEmpty,
            (Action::Apply, _) => Why::Set,
            (Action::Missing | Action::AlreadyDone, _) => Why::Gone,
            (_, Some(left)) => why(left),
            // Registry entries have no word of their own; the page counts files here.
            (_, None) => continue,
        };
        let folder = matches!(item.change, Change::RemoveEmptyFolder { .. });
        if folder && why != Why::NotEmpty {
            continue;
        }
        add(&mut kept.rows[row].left, why, 1);
        let stays = file(&item.change, &item.old, Fate::Stayed(why));
        kept.rows[row].stay.push(stays);
    }
    let mut planned = Vec::new();
    let mut programs: Vec<OpenProgram> = Vec::new();
    for (n, row) in kept.rows.iter_mut().enumerate() {
        let mut counts = std::mem::take(&mut goes[n]);
        counts.left = row.left.clone();
        if let Some(program) = &mut row.open {
            if !programs.iter().any(|p| p.name == program.name) {
                programs.push(program.clone());
            }
            // Its files are told with it, not as going.
            let (files, bytes) = open.get(&n).copied().unwrap_or_default();
            (program.files, program.bytes) = (files, bytes);
            (counts.files, counts.bytes) = (files, bytes);
        }
        planned.push(Planned {
            label: row.label.clone(),
            loses: row.loses.clone(),
            program: row.program.as_ref().map(|p| p.name.clone()),
            counts,
            missing: row.missing.clone(),
            added: added[n],
            shared: shared[n],
        });
    }
    let looked = Looked {
        rest: kept.rest,
        databases,
        held: held as u64,
        partial: made.cut_short.is_some(),
        ..Looked::of(planned, programs)
    };
    Ok((kept, looked))
}

fn shown(path: &std::path::Path, bytes: u64, why: Why) -> File {
    File {
        path: path.display().to_string(),
        registry: false,
        bytes,
        fate: Fate::Stayed(why),
    }
}
