//! What isn't the program's: everything the other installed programs name, and what starts on this
//! PC. All of it is read before anything is listed. One entry that can't be read could be the one
//! that names a folder, so there is no list without it.

use mcl_changes::RegKey;

use crate::path::{Resolved, cuts, last, low, parent, pieces, resolve, target, tidy, within};
use crate::{Item, Kind, Pc, Place, UNINSTALL, Unread, What, Why, name, named, roots, text};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";

/// How deep, and how many files, the Start menu and the desktop are read for shortcuts.
const DEEPEST: usize = 6;
const MOST_SHORTCUTS: usize = 10_000;

/// A place a text names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// The path itself, and the folder it stands for: itself, or the one its file is in.
    pub path: String,
    pub folder: String,
    pub there: bool,
    /// Windows doesn't say what is there, and a short name in it may stand for any folder: the path is
    /// its whole drive.
    pub anywhere: bool,
}

impl Held {
    fn new(at: &Resolved) -> Held {
        let path = low(&at.path);
        // Of what isn't there, an ending says that it was a file.
        let is_folder = at.folder || (!at.there && !last(&path).contains('.'));
        let folder = match parent(&path) {
            Some(above) if !is_folder => above.to_owned(),
            _ => path.clone(),
        };
        Held {
            path,
            folder,
            there: at.there,
            anywhere: false,
        }
    }
}

/// Every place `text` may name. A line without quotes has several ends: when the whole is there it is
/// meant, else each end that is there and each that is a program's, else all of them.
pub fn places_in(pc: &dyn Pc, text: &str) -> Vec<Held> {
    let mut out: Vec<Held> = Vec::new();
    let mut add = |held: Held| {
        if !out.contains(&held) {
            out.push(held);
        }
    };
    for piece in pieces(&pc.expand(text)) {
        if let Some(whole) = resolve(pc, piece)
            && whole.there
        {
            add(Held::new(&whole));
            continue;
        }
        let ends = cuts(piece);
        let known: Vec<(&str, Option<Resolved>)> =
            ends.iter().map(|c| (*c, resolve(pc, c))).collect();
        let sure = |(cut, at): &&(&str, Option<Resolved>)| {
            at.as_ref().is_none_or(|a| a.there) || cut.to_lowercase().ends_with(".exe")
        };
        let mut meant: Vec<_> = known.iter().filter(sure).collect();
        if meant.is_empty() {
            meant = known.iter().collect();
        }
        for (cut, at) in meant {
            match at {
                Some(at) => add(Held::new(at)),
                // Not known: taken as there.
                None => {
                    let Some(mut path) = tidy(cut).map(|p| low(&p)) else {
                        continue;
                    };
                    let anywhere = path.contains('~');
                    if anywhere {
                        path.truncate(2);
                    }
                    add(Held {
                        folder: path.clone(),
                        path,
                        there: true,
                        anywhere,
                    });
                }
            }
        }
    }
    out
}

/// The other installed programs.
#[derive(Default)]
pub struct Others {
    names: Vec<String>,
    publishers: Vec<String>,
    held: Vec<Held>,
    /// The publishers of programs that don't say where they are.
    silent: Vec<String>,
}

impl Others {
    /// Reads the entry of every program but `own`: also the ones Windows' list leaves out.
    pub fn read(pc: &dyn Pc, own: &RegKey) -> Result<Others, Unread> {
        let mut out = Others::default();
        for root in roots(pc, UNINSTALL) {
            for name in pc.keys(&root)? {
                let entry = root.child(&name);
                if entry != *own {
                    out.add(pc, &name, &entry)?;
                }
            }
        }
        Ok(out)
    }

    fn add(&mut self, pc: &dyn Pc, entry_name: &str, entry: &RegKey) -> Result<(), Unread> {
        let values = pc.values(entry)?;
        let shown = named(&values, "DisplayName");
        // A key that is a product's code says no name.
        let own_name = (!entry_name.starts_with('{')).then(|| entry_name.to_owned());
        for says in shown.iter().chain(&own_name) {
            self.names.extend([name::key(says), name::base(says)]);
        }
        let held: Vec<Held> = values
            .iter()
            .filter_map(|v| text(&v.value))
            .flat_map(|t| places_in(pc, &t))
            .collect();
        if let Some(publisher) = named(&values, "Publisher").map(|p| name::publisher(&p)) {
            if held.is_empty() {
                self.silent.push(publisher.clone());
            }
            self.publishers.push(publisher);
        }
        self.held.extend(held);
        Ok(())
    }

    /// Whether one of them names `folder`, something in it, or a folder it is in. `wide` tells the
    /// folders that hold many programs, which say nothing of the ones in them.
    pub fn hold(&self, folder: &str, wide: &dyn Fn(&str) -> bool) -> bool {
        self.held.iter().any(|h| {
            let above = within(folder, &h.folder) && (h.anywhere || !wide(&h.folder));
            above || within(&h.path, folder)
        })
    }

    /// Whether `path` is in a folder of one of them.
    pub fn have(&self, path: &str, wide: &dyn Fn(&str) -> bool) -> bool {
        let mut own = self.held.iter().filter(|h| h.anywhere || !wide(&h.folder));
        own.any(|h| within(path, &h.folder))
    }

    /// Whether a name, as [`name::key`] gives it, could mean one of them or its publisher.
    pub fn could_mean(&self, key: &str) -> bool {
        let same = |n: &String| {
            n.starts_with(key) || (n.chars().count() > 2 && key.starts_with(n.as_str()))
        };
        self.names.iter().any(same) || self.publishers.iter().any(|p| p == key)
    }

    /// Whether another program of `publisher` doesn't say where it is.
    pub fn silent(&self, publisher: &str) -> bool {
        self.silent.iter().any(|p| p == publisher)
    }
}

/// Something on this PC that starts a program.
pub struct Start {
    pub what: What,
    /// What it starts, one line for each.
    pub commands: Vec<String>,
    /// The program of each; none when that isn't known.
    pub targets: Vec<Option<Resolved>>,
    /// Every place its lines name.
    pub names: Vec<Held>,
    pub everyones: bool,
    /// It is on, and something Mister Cleaner may offer to take out.
    pub offered: bool,
    pub size: Option<u64>,
}

impl Start {
    fn new(pc: &dyn Pc, what: What, commands: Vec<String>, everyones: bool) -> Start {
        let program = |c: &String| target(pc, &pc.expand(c));
        Start {
            what,
            targets: commands.iter().map(program).collect(),
            names: commands.iter().flat_map(|c| places_in(pc, c)).collect(),
            commands,
            everyones,
            offered: true,
            size: None,
        }
    }

    /// Whether everything it starts is in `folder`.
    pub fn leads_into(&self, folder: &str) -> bool {
        let inside =
            |t: &Option<Resolved>| t.as_ref().is_some_and(|t| within(&low(&t.path), folder));
        !self.targets.is_empty() && self.targets.iter().all(inside)
    }

    /// Whether a file it starts is still there.
    pub fn works(&self) -> bool {
        self.targets.iter().flatten().any(|t| t.there)
    }
}

/// Everything on this PC that starts a program, and the places of shortcuts that couldn't be read.
pub fn starts(pc: &dyn Pc, go_on: &dyn Fn() -> bool) -> Result<(Vec<Start>, Vec<String>), Why> {
    let unread = |_: Unread| Why::StartsUnread;
    let is_machines = |key: &RegKey| key.root == mcl_changes::RegRoot::LocalMachine;
    let mut out = Vec::new();
    for key in roots(pc, RUN) {
        for v in pc.values(&key).map_err(unread)? {
            let Some(command) = text(&v.value) else {
                continue;
            };
            let what = What::Value {
                key: key.clone(),
                name: v.name,
                command: command.clone(),
            };
            out.push(Start::new(pc, what, vec![command], is_machines(&key)));
        }
    }
    // Both views show the same App Paths.
    for key in roots(pc, APP_PATHS) {
        if key.view != mcl_changes::RegView::Native {
            continue;
        }
        for name in pc.keys(&key).map_err(unread)? {
            let own = key.child(&name);
            let Some(command) = named(&pc.values(&own).map_err(unread)?, "") else {
                continue;
            };
            let everyones = is_machines(&own);
            out.push(Start::new(
                pc,
                What::Key { key: own },
                vec![command],
                everyones,
            ));
        }
    }
    for task in pc.tasks().map_err(unread)? {
        let known: Vec<String> = task.starts.iter().flatten().cloned().collect();
        let whole = known.len() == task.starts.len();
        let windows = task.path.to_lowercase().starts_with(r"\microsoft\");
        let mut start = Start::new(pc, What::Task { path: task.path }, known, true);
        start.offered = task.on && whole && !windows;
        out.push(start);
    }
    for s in pc.services().map_err(unread)? {
        let what = What::Service {
            name: s.name,
            shown: s.shown,
        };
        let mut start = Start::new(pc, what, vec![s.command], true);
        // Windows may need a driver to start, also one whose file is gone.
        start.offered = !s.driver && s.start != mcl_changes::StartType::Disabled;
        out.push(start);
    }
    let mut closed = Vec::new();
    for (place, everyones) in [
        (Place::StartMenu, false),
        (Place::EveryonesStartMenu, true),
        (Place::Desktop, false),
        (Place::EveryonesDesktop, true),
    ] {
        if let Some(folder) = pc.place(place) {
            shortcuts(pc, &folder, everyones, go_on, &mut out, &mut closed)?;
        }
    }
    Ok((out, closed))
}

/// The shortcuts in `folder`, all the way down. The desktop's folders are a person's own: only the
/// shortcuts directly on it are read.
fn shortcuts(
    pc: &dyn Pc,
    folder: &str,
    everyones: bool,
    go_on: &dyn Fn() -> bool,
    out: &mut Vec<Start>,
    closed: &mut Vec<String>,
) -> Result<(), Why> {
    let desktop = [Place::Desktop, Place::EveryonesDesktop]
        .iter()
        .any(|p| pc.place(*p).is_some_and(|d| low(&d) == low(folder)));
    let mut to_do = vec![(folder.to_owned(), 0)];
    let mut seen = 0;
    while let Some((at, depth)) = to_do.pop() {
        if !go_on() {
            return Err(Why::Stopped);
        }
        let Ok(items) = pc.list(&at) else {
            closed.push(at);
            continue;
        };
        for Item { name, kind, size } in items {
            let path = format!("{at}\\{name}");
            match kind {
                Kind::Folder if !desktop && depth < DEEPEST => to_do.push((path, depth + 1)),
                Kind::File if name.to_lowercase().ends_with(".lnk") => {
                    seen += 1;
                    if seen > MOST_SHORTCUTS {
                        closed.push(folder.to_owned());
                        return Ok(());
                    }
                    let Ok(target) = pc.shortcut(&path) else {
                        closed.push(path);
                        continue;
                    };
                    let Some(target) = target else { continue };
                    // A shortcut names its file without quotes and nothing behind it.
                    let command = format!("\"{target}\"");
                    let what = What::Shortcut { path, target };
                    let mut start = Start::new(pc, what, vec![command], everyones);
                    start.size = Some(size);
                    out.push(start);
                }
                _ => {}
            }
        }
    }
    Ok(())
}
