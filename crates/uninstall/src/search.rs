//! The two looks at one program: while it is installed ([`before`]), and once its entry is gone
//! ([`after`]). Both search the same way; what the first didn't see is never sure in the second.

use std::collections::{BTreeMap, BTreeSet};

use mcl_changes::{RegKey, RegRoot};

use crate::contents::{self, Contents};
use crate::others::{Others, Start, places_in, starts};
use crate::path::{last, low, parent, resolve, target, tidy, within};
use crate::{
    Doubt, Kind, Left, Leftover, Pc, Place, Proof, Unread, What, Why, name, named, roots, text,
};

/// The most keys read in one program's key.
const MOST_KEYS: usize = 5_000;

/// Folders in the account's and everyone's data that are Windows' own or hold many programs'.
const CLOSED: [&str; 5] = [
    "Microsoft",
    "Packages",
    "Package Cache",
    "Temp",
    "VirtualStore",
];

/// A folder programs are, or keep their data, in.
struct Top {
    /// As [`low`] gives it, and as Windows spells it.
    low: String,
    path: String,
    /// Programs keep what a person set up here.
    settings: bool,
    everyones: bool,
}

/// Where Windows keeps programs, their data, itself and the person's own things.
struct Folders {
    tops: Vec<Top>,
    /// Nothing in one of these, and none that holds one, is ever listed.
    closed: Vec<String>,
    /// The account's profile, and the folder all profiles are in.
    profile: String,
    profiles: String,
}

impl Folders {
    fn of(pc: &dyn Pc) -> Option<Folders> {
        let real = |path: &str| {
            let at = resolve(pc, path)?;
            Some(at.path)
        };
        let place = |p| real(&pc.place(p)?);
        let profile = low(&place(Place::Profile)?);
        let local = place(Place::Local)?;
        let mut tops = Vec::new();
        let mut top = |path: String, settings, everyones| {
            tops.push(Top {
                low: low(&path),
                path,
                settings,
                everyones,
            });
        };
        top(place(Place::ProgramFiles)?, false, true);
        if pc.two_views() {
            top(place(Place::ProgramFiles32)?, false, true);
        }
        top(place(Place::ProgramData)?, true, true);
        top(place(Place::Roaming)?, true, false);
        top(format!("{local}\\Programs"), false, false);
        top(local, true, false);
        if let Some(path) = place(Place::LocalLow) {
            top(path, true, false);
        }
        let mut closed = vec![low(&place(Place::Windows)?)];
        for t in &tops {
            let inside: &[&str] = if t.settings {
                &CLOSED
            } else {
                &["Common Files", "WindowsApps", "ModifiableWindowsApps"]
            };
            closed.extend(inside.iter().map(|n| low(&format!("{}\\{n}", t.low))));
        }
        for own in pc.personal().ok()? {
            // One on another computer, or on a drive that isn't there, holds no folder of this PC's.
            closed.extend(real(&own).or_else(|| tidy(&own)).map(|p| low(&p)));
        }
        Some(Folders {
            profiles: parent(&profile)?.to_owned(),
            profile,
            tops,
            closed,
        })
    }

    /// Whether `folder` says nothing of where a program is: Windows', an installer's own, one of many
    /// programs or a person's.
    fn says_nothing(&self, folder: &str) -> bool {
        self.wide(folder)
            || self.closed.iter().any(|c| within(folder, c))
            || folder.contains(r"\installshield installation information")
    }

    /// Whether `folder` holds a whole place of many programs.
    fn wide(&self, folder: &str) -> bool {
        self.tops.iter().any(|t| within(&t.low, folder))
    }

    /// Where `folder` is, when one there may be listed at all: `Some(None)` for a place where
    /// programs usually aren't.
    fn usable(&self, folder: &str) -> Option<Option<&Top>> {
        let shut = |c: &String| within(folder, c) || within(c, folder);
        if parent(folder).is_none() || self.wide(folder) || self.closed.iter().any(shut) {
            return None;
        }
        let holding = self.tops.iter().filter(|t| within(folder, &t.low));
        match holding.max_by_key(|t| t.low.len()) {
            Some(top) => Some(Some(top)),
            None if within(folder, &self.profile) || within(folder, &self.profiles) => None,
            None => Some(None),
        }
    }
}

/// The folder the program was installed in.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Home {
    path: String,
    proof: Proof,
    doubts: Vec<Doubt>,
}

impl Home {
    fn low(&self) -> String {
        low(&self.path)
    }
}

/// What the first look saw of one thing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Noted {
    /// What it starts.
    commands: Vec<String>,
    /// What was in a folder; none when that isn't known.
    names: Option<BTreeSet<String>>,
}

/// A program as it was before its uninstall, and what it had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Before {
    entry: RegKey,
    name: String,
    publisher: Option<String>,
    home: Option<Home>,
    /// Its folder, when another program uses it too: nothing in it is anybody's alone.
    shared: Option<String>,
    seen: BTreeMap<String, Noted>,
}

impl Before {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The program's own folder, when one is known to be its own.
    pub fn folder(&self) -> Option<&str> {
        self.home.as_ref().map(|h| h.path.as_str())
    }

    fn for_one_account(&self) -> bool {
        self.entry.root != RegRoot::LocalMachine
    }

    /// Whether a name is this program's, with or without its version.
    fn has_name(&self, key: &str) -> bool {
        name::says_whose(key) && (key == name::key(&self.name) || key == name::base(&self.name))
    }

    fn has_publisher(&self, key: &str) -> bool {
        name::says_whose(key) && self.publisher.as_deref() == Some(key)
    }

    /// Whether a name could be its publisher's as well.
    fn is_near_publisher(&self, key: &str) -> bool {
        self.publisher
            .as_deref()
            .is_some_and(|p| name::near(p, key))
    }
}

/// What is left of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The surest first.
    pub leftovers: Vec<Leftover>,
    /// What is still there and isn't listed, with why.
    pub left: Vec<(String, Left)>,
    /// Places that couldn't be read.
    pub unread: Vec<String>,
    /// Windows doesn't show this account every scheduled task.
    pub tasks_hidden: bool,
}

impl Found {
    /// What the search didn't see, to be said with the list.
    pub fn limits(&self) -> Vec<&'static str> {
        let mut out = vec!["Programs and files of other accounts of this PC weren't looked at."];
        out.extend(self.tasks_hidden.then_some(
            "Without administrator rights Windows leaves out some scheduled tasks and doesn't say which.",
        ));
        out
    }
}

/// Notes what the program with this entry has. To be asked right before its uninstaller starts.
pub fn before(pc: &dyn Pc, entry: &RegKey, go_on: &dyn Fn() -> bool) -> Result<Before, Why> {
    if !pc.key_exists(entry).map_err(|_| Why::EntryUnread)? {
        return Err(Why::NoEntry);
    }
    let values = pc.values(entry).map_err(|_| Why::EntryUnread)?;
    let key_name = entry.path.rsplit('\\').next().unwrap_or_default();
    let mut program = Before {
        entry: entry.clone(),
        name: named(&values, "DisplayName").unwrap_or_else(|| key_name.to_owned()),
        publisher: named(&values, "Publisher").map(|p| name::publisher(&p)),
        home: None,
        shared: None,
        seen: BTreeMap::new(),
    };
    let look = Look::new(pc, entry, go_on)?;
    program.home = look.home(&program, |value| named(&values, value));
    look.part(&mut program);
    let (cands, _, _) = look.all(&program)?;
    program.seen = cands
        .into_iter()
        .map(|c| (c.item.what.id(), c.noted))
        .collect();
    Ok(program)
}

/// What is left of the program, once its uninstaller has ended.
pub fn after(pc: &dyn Pc, before: &Before, go_on: &dyn Fn() -> bool) -> Result<Found, Why> {
    if pc.key_exists(&before.entry).map_err(|_| Why::EntryUnread)? {
        return Err(Why::StillInstalled);
    }
    let look = Look::new(pc, &before.entry, go_on)?;
    let mut now = before.clone();
    look.part(&mut now);
    let (cands, mut left, unread) = look.all(&now)?;
    if let Some(shared) = &now.shared
        && resolve(pc, shared).is_none_or(|at| at.there)
    {
        left.push((shared.clone(), Left::Shared));
    }
    let mut leftovers: Vec<Leftover> = cands
        .into_iter()
        .map(|c| c.compared(before.seen.get(&c.item.what.id())))
        .collect();
    leftovers.sort_by_cached_key(|l| {
        let level = std::cmp::Reverse(l.level());
        (level, l.what.kind(), l.what.place().to_lowercase())
    });
    Ok(Found {
        leftovers,
        left,
        unread,
        tasks_hidden: !pc.sees_all_tasks(),
    })
}

/// Something found, before it is compared with the first look.
struct Cand {
    item: Leftover,
    noted: Noted,
}

impl Cand {
    /// The leftover this is, next to what the first look saw of it.
    fn compared(&self, first: Option<&Noted>) -> Leftover {
        let mut item = self.item.clone();
        match first {
            Some(first) if first.commands == self.noted.commands => {
                let grown = match (&first.names, &self.noted.names) {
                    (Some(then), Some(now)) => !now.is_subset(then),
                    (None, None) => false,
                    _ => true,
                };
                if grown {
                    item.doubts.push(Doubt::Grown);
                }
            }
            _ => item.doubts.push(Doubt::New),
        }
        item.doubts.sort_unstable();
        item.doubts.dedup();
        item
    }
}

type All = (Vec<Cand>, Vec<(String, Left)>, Vec<String>);

/// A key or folder with the program's name: the name's own proof, and whether it is the
/// publisher's too.
struct ByName {
    path: String,
    proof: Proof,
    publishers: bool,
}

/// One look at the PC: what the others have and what starts is read once.
struct Look<'a> {
    pc: &'a dyn Pc,
    go_on: &'a dyn Fn() -> bool,
    folders: Folders,
    others: Others,
    starts: Vec<Start>,
    /// Places of shortcuts that couldn't be read.
    closed: Vec<String>,
}

impl<'a> Look<'a> {
    fn new(pc: &'a dyn Pc, own: &RegKey, go_on: &'a dyn Fn() -> bool) -> Result<Look<'a>, Why> {
        let folders = Folders::of(pc).ok_or(Why::FoldersUnread)?;
        let others =
            Others::read(pc, own, &|f| folders.says_nothing(f)).map_err(|_| Why::OthersUnread)?;
        let (starts, closed) = starts(pc, go_on)?;
        Ok(Look {
            pc,
            go_on,
            folders,
            others,
            starts,
            closed,
        })
    }

    fn held(&self, folder: &str) -> bool {
        self.others.hold(folder, &|f| self.folders.wide(f))
    }

    /// Whether something on this PC starts, or names, a file that is there in `folder`.
    fn in_use(&self, folder: &str) -> bool {
        let mut names = self.starts.iter().flat_map(|s| &s.names);
        names.any(|n| n.there && within(&n.path, folder))
    }

    /// The program's own folder, from what its entry says (`value`).
    fn home(&self, program: &Before, value: impl Fn(&str) -> Option<String>) -> Option<Home> {
        let said = value("InstallLocation").and_then(|at| {
            let at = self.pc.expand(at.trim().trim_matches('"'));
            resolve(self.pc, &at).filter(|r| r.there && r.folder)
        });
        let of_a_file = || {
            ["UninstallString", "DisplayIcon"].iter().find_map(|v| {
                let file = target(self.pc, &self.pc.expand(&value(v)?))?;
                let folder = parent(&file.path)?.to_owned();
                // Without the program's name the folder may be an installer's own.
                (file.there && name::fits(last(&folder), &program.name)).then_some(folder)
            })
        };
        let (path, proof) = match said {
            Some(at) => (at.path, Proof::SaysInstalled),
            None => (of_a_file()?, Proof::HeldItsFile),
        };
        let place = self.folders.usable(&low(&path))?;
        let (key, fits) = (
            name::key(last(&path)),
            name::fits(last(&path), &program.name),
        );
        let publishers = program.is_near_publisher(&key);
        // The publisher's folder is every program's of theirs, also of ones to come.
        if publishers && !fits {
            return None;
        }
        let mut doubts = Vec::new();
        doubts.extend(publishers.then_some(Doubt::PublishersName));
        doubts.extend((!fits).then_some(Doubt::OtherName));
        doubts.extend(place.is_none().then_some(Doubt::OddPlace));
        Some(Home {
            path,
            proof,
            doubts,
        })
    }

    /// Takes the program's folder away from it when another program has a part in it.
    fn part(&self, program: &mut Before) {
        if program.home.as_ref().is_some_and(|h| self.held(&h.low())) {
            program.shared = program.home.take().map(|h| h.path);
        }
        let publisher = program.publisher.as_deref();
        let silent = self.others.silent(&program.name, publisher);
        if let Some(home) = &mut program.home
            && silent
        {
            home.doubts.push(Doubt::SilentSibling);
        }
    }

    fn all(&self, program: &Before) -> Result<All, Why> {
        let (mut out, mut left, mut unread) = (Vec::new(), Vec::new(), self.closed.clone());
        self.folders(program, &mut out, &mut left, &mut unread)?;
        self.keys(program, &mut out, &mut unread)?;
        self.starters(program, &mut out);
        Ok((out, left, unread))
    }

    /// The program's own folder, and the ones that have its name.
    fn folders(
        &self,
        program: &Before,
        out: &mut Vec<Cand>,
        left: &mut Vec<(String, Left)>,
        unread: &mut Vec<String>,
    ) -> Result<(), Why> {
        let home = program.home.as_ref();
        let mut found: Vec<(String, Proof, Vec<Doubt>)> = Vec::new();
        if let Some(home) = home {
            // Read again: a link may have taken its place.
            let there = resolve(self.pc, &home.path);
            if there.is_some_and(|r| r.there && r.folder && low(&r.path) == home.low()) {
                found.push((home.path.clone(), home.proof, home.doubts.clone()));
            }
        }
        for top in &self.folders.tops {
            let list = |folder: &str| -> Result<Vec<String>, Unread> {
                let items = self.pc.list(folder)?.into_iter();
                let folders = items.filter(|i| i.kind == Kind::Folder);
                Ok(folders.map(|i| i.name).collect())
            };
            let Ok(named) = self.by_name(program, &top.path, '\\', &list) else {
                unread.push(top.path.clone());
                continue;
            };
            for n in named {
                let own = low(&n.path);
                let same =
                    resolve(self.pc, &n.path).is_some_and(|r| r.there && low(&r.path) == own);
                let known = found.iter().any(|(p, _, _)| low(p) == own);
                if known || !same || self.held(&own) || self.folders.usable(&own).is_none() {
                    continue;
                }
                let doubts = n.publishers.then_some(Doubt::PublishersName);
                found.push((n.path, n.proof, doubts.into_iter().collect()));
            }
        }
        for (path, proof, mut doubts) in found {
            let own = low(&path);
            let Some(top) = self.folders.usable(&own) else {
                continue;
            };
            let holds: Contents = match contents::look(self.pc, &path, self.go_on)? {
                Ok(holds) => holds,
                Err(why) => {
                    left.push((path, why));
                    continue;
                }
            };
            let everyones = top.is_none_or(|t| t.everyones);
            doubts.extend(top.is_some_and(|t| t.settings).then_some(Doubt::Settings));
            doubts.extend(self.in_use(&own).then_some(Doubt::InUse));
            doubts.extend(holds.programs.then_some(Doubt::HoldsPrograms));
            doubts.extend(holds.links.then_some(Doubt::HoldsLink));
            doubts.extend(holds.unknown.then_some(Doubt::UnknownFiles));
            doubts.extend((!self.pc.sees_all_tasks()).then_some(Doubt::TasksHidden));
            doubts.extend((everyones && program.for_one_account()).then_some(Doubt::OtherAccounts));
            out.push(Cand {
                item: Leftover {
                    what: What::Folder { path },
                    proof,
                    doubts,
                    size: Some(holds.size),
                    files: Some(holds.files),
                    everyones,
                },
                noted: Noted {
                    commands: Vec::new(),
                    names: Some(holds.names),
                },
            });
        }
        Ok(())
    }

    /// What directly in `top` has the program's name, or has it in the publisher's. A name that could
    /// mean a program that is still installed is nobody's.
    fn by_name(
        &self,
        program: &Before,
        top: &str,
        mark: char,
        list: &dyn Fn(&str) -> Result<Vec<String>, Unread>,
    ) -> Result<Vec<ByName>, Unread> {
        let mut out = Vec::new();
        let is_its = |key: &str| program.has_name(key) && !self.others.could_mean(key);
        for child in list(top)? {
            let key = name::key(&child);
            let path = format!("{top}{mark}{child}");
            let publishers = program.has_publisher(&key);
            if is_its(&key) {
                out.push(ByName {
                    path,
                    proof: Proof::NameOnly,
                    publishers: program.is_near_publisher(&key),
                });
            } else if publishers {
                for inner in list(&path)? {
                    if is_its(&name::key(&inner)) {
                        out.push(ByName {
                            path: format!("{path}{mark}{inner}"),
                            proof: Proof::PublisherAndName,
                            publishers: false,
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    /// The registry keys that have the program's name.
    fn keys(
        &self,
        program: &Before,
        out: &mut Vec<Cand>,
        unread: &mut Vec<String>,
    ) -> Result<(), Why> {
        for root in roots(self.pc, "Software") {
            let at = |path: &str| RegKey::new(root.root, path).in_view(root.view);
            let list = |path: &str| self.pc.keys(&at(path));
            let Ok(named) = self.by_name(program, &root.path, '\\', &list) else {
                unread.push(root.to_string());
                continue;
            };
            for n in named {
                let key = at(&n.path);
                let Ok(texts) = self.texts(&key)? else {
                    unread.push(key.to_string());
                    continue;
                };
                let names: Vec<_> = texts.iter().flat_map(|t| places_in(self.pc, t)).collect();
                let wide = |f: &str| self.folders.wide(f);
                if names.iter().any(|p| self.others.have(&p.path, &wide)) {
                    continue;
                }
                let home = program.home.as_ref();
                let leads = home.filter(|h| names.iter().any(|p| within(&p.path, &h.low())));
                let everyones = root.root == RegRoot::LocalMachine;
                let mut doubts = leads.map(|h| h.doubts.clone()).unwrap_or_default();
                doubts.extend(n.publishers.then_some(Doubt::PublishersName));
                // Everyone's too: it may hold a licence.
                doubts.push(Doubt::Settings);
                let used = leads.is_some_and(|h| self.in_use(&h.low()));
                doubts.extend(used.then_some(Doubt::InUse));
                let all = everyones && program.for_one_account();
                doubts.extend(all.then_some(Doubt::OtherAccounts));
                out.push(Cand {
                    item: Leftover {
                        what: What::Key { key },
                        proof: leads.map_or(n.proof, |_| Proof::NamesItsFolder),
                        doubts,
                        size: None,
                        files: None,
                        everyones,
                    },
                    noted: Noted {
                        commands: Vec::new(),
                        names: None,
                    },
                });
            }
        }
        Ok(())
    }

    /// Every text in `key` and the keys under it; `Err` inside when not all of it can be read.
    fn texts(&self, key: &RegKey) -> Result<Result<Vec<String>, Unread>, Why> {
        let (mut out, mut to_do, mut seen) = (Vec::new(), vec![key.clone()], 0);
        while let Some(key) = to_do.pop() {
            seen += 1;
            if !(self.go_on)() {
                return Err(Why::Stopped);
            }
            let (Ok(values), Ok(keys)) = (self.pc.values(&key), self.pc.keys(&key)) else {
                return Ok(Err(Unread));
            };
            if seen + to_do.len() + keys.len() > MOST_KEYS {
                return Ok(Err(Unread));
            }
            out.extend(values.iter().filter_map(|v| text(&v.value)));
            to_do.extend(keys.iter().map(|k| key.child(k)));
        }
        Ok(Ok(out))
    }

    /// What starts a file in the program's folder, and nothing else.
    fn starters(&self, program: &Before, out: &mut Vec<Cand>) {
        let Some(home) = &program.home else { return };
        let folder = home.low();
        for s in &self.starts {
            if !s.offered || !s.leads_into(&folder) {
                continue;
            }
            let mut doubts = home.doubts.clone();
            doubts.extend(s.works().then_some(Doubt::StillWorks));
            let all = s.everyones && program.for_one_account();
            doubts.extend(all.then_some(Doubt::OtherAccounts));
            out.push(Cand {
                item: Leftover {
                    what: s.what.clone(),
                    proof: Proof::LeadsThere,
                    doubts,
                    size: s.size,
                    files: None,
                    everyones: s.everyones,
                },
                noted: Noted {
                    commands: s.commands.clone(),
                    names: None,
                },
            });
        }
    }
}
