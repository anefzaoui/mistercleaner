//! A stand-in for the change engine, on the made-up PC: what the page is tried and shown with.
//! It judges with the real rules and writes nothing, no file either.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use mcl_changes::{RegKey, RegTree, RegValue};
use mcl_registry::fake::{FakePc, hkcu};
use mcl_registry::{Again, Entry, Finding, Pc, again, backup, real_key};

use super::{
    Became, Ended, Failed, Fixed, Fixer, News, NoFile, Order, PutBack, StaysOut, Why, name,
};
use super::{past, told};
use crate::cleaning::clean::{
    self, Cleaner, CutFile, Day, Deleted, Fate, File, How, Moment, Of, Progress,
};
use crate::cleaning::task::Selected;

/// The backup file's name, always the same.
pub const FILE: &str = "mistercleaner_20261224_0930.reg";

/// The made-up PC, and what was taken out of it.
struct Kept {
    pc: FakePc,
    /// Fix 1 is the first.
    fixes: Vec<Earlier>,
    /// The next entry to put back comes back only in part, once.
    in_part: bool,
}

struct Earlier {
    at: Moment,
    file: Option<String>,
    entries: Vec<(Entry, Fate)>,
}

pub struct StandIn {
    kept: Rc<RefCell<Kept>>,
    /// Entries that Windows doesn't let go, by their data.
    pub refused: Vec<String>,
    /// Fixes nothing, and says so.
    pub off: Option<&'static str>,
    pub no_file: Option<NoFile>,
    /// Entries that belong to administrators, by their data.
    pub no_way_back: Vec<String>,
    /// It stands for this PC, where nothing may be fixed yet.
    pub real: Rc<Cell<bool>>,
    /// Why a fix isn't even started.
    pub fails: Rc<Cell<Option<Failed>>>,
    /// Something puts the first fixed entry back by itself.
    pub in_the_way: bool,
    /// A fix waits before this entry: for pictures.
    pub holds_at: Option<usize>,
    order: Option<(u64, Ordered)>,
    /// The backup file written since the last look.
    file: Option<String>,
    stopped: bool,
}

enum Ordered {
    Look(Order),
    BackUp(Order),
    Fix(Order, Vec<Became>),
    Undo(Vec<u64>),
}

fn at(month: u8, day: u8, hour: u8, minute: u8) -> Moment {
    Moment {
        year: 2026,
        day: Day { month, day },
        hour,
        minute,
        today: false,
        this_year: true,
    }
}

impl StandIn {
    pub fn new(pc: FakePc) -> StandIn {
        let fixes = Vec::new();
        StandIn {
            kept: Rc::new(RefCell::new(Kept {
                pc,
                fixes,
                in_part: false,
            })),
            refused: Vec::new(),
            off: None,
            no_file: None,
            no_way_back: Vec::new(),
            real: Rc::default(),
            fails: Rc::default(),
            in_the_way: false,
            holds_at: None,
            order: None,
            file: None,
            stopped: false,
        }
    }

    /// Something else changes the made-up PC.
    #[cfg(test)]
    pub fn change(&self, change: impl FnOnce(&mut FakePc)) {
        change(&mut self.kept.borrow_mut().pc);
    }

    /// The next undo puts its first entry back only in part.
    #[cfg(test)]
    pub fn undo_in_part(&self) {
        self.kept.borrow_mut().in_part = true;
    }

    /// Two fixes were made before: one that was undone, then one that wasn't.
    pub fn with_earlier(self) -> StandIn {
        let run = hkcu(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let shown =
            hkcu(r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache");
        let value = |key: &RegKey, name: &str, text: &str| Entry::Value {
            key: key.clone(),
            name: name.into(),
            value: RegValue::sz(text),
        };
        let kite = r"C:\Program Files\Example Kite\kite.exe";
        let lamp = r"C:\Program Files\Example Lamp\lamp.exe";
        self.kept.borrow_mut().fixes = vec![
            Earlier {
                at: at(12, 2, 8, 15),
                file: None,
                entries: vec![(value(&run, "Example Lamp", lamp), Fate::Back)],
            },
            Earlier {
                at: at(12, 20, 18, 3),
                file: Some("mistercleaner_20261220_1803.reg".into()),
                entries: vec![
                    (value(&run, "Example Kite", kite), Fate::Kept),
                    (value(&shown, kite, "Example Kite"), Fate::Kept),
                    (value(&shown, lamp, "Example Lamp"), Fate::Kept),
                ],
            },
        ];
        self
    }

    fn take_out(&mut self, finding: &Finding) -> Became {
        let mut kept = self.kept.borrow_mut();
        if let Some(became) = kept.judge(finding) {
            return became;
        }
        if self.refused.contains(&finding.data) {
            return Became::Left(Why::Refused);
        }
        match &finding.entry {
            Entry::Value { key, name, .. } => kept.pc.remove_value(key, name),
            Entry::Key { key, .. } => kept.pc.remove(key),
        }
        Became::Fixed
    }

    fn end(&mut self, order: &Order, mut became: Vec<Became>) -> Fixed {
        let ended = (became.len() < order.entries().len()).then_some(Ended::Stopped);
        became.resize(order.entries().len(), Became::NotReached);
        let pairs = order.entries().iter().zip(&became);
        let out = pairs.filter(|(_, b)| **b == Became::Fixed);
        let entries: Vec<_> = out.map(|(f, _)| (f.entry.clone(), Fate::Kept)).collect();
        let mut kept = self.kept.borrow_mut();
        if let Some((first, _)) = entries.first().filter(|_| self.in_the_way) {
            kept.put(first);
        }
        kept.fixes.push(Earlier {
            at: Moment {
                today: true,
                ..at(12, 24, 9, 30)
            },
            file: self.file.clone(),
            entries,
        });
        Fixed {
            run: kept.fixes.len() as u64,
            became,
            ended,
        }
    }
}

impl Kept {
    fn judge(&self, finding: &Finding) -> Option<Became> {
        match again(&self.pc, finding) {
            Again::Same => None,
            Again::Changed => Some(Became::Left(Why::Changed)),
            Again::Gone => Some(Became::Gone),
            Again::Unread => Some(Became::Left(Why::Unread)),
        }
    }

    fn is_there(&self, entry: &Entry) -> bool {
        let (Entry::Value { key, .. } | Entry::Key { key, .. }) = entry;
        // What can't be read counts as there: nothing is put over it.
        let Ok(real) = real_key(&self.pc, key) else {
            return true;
        };
        match entry {
            Entry::Value { name, .. } => {
                let values = self.pc.values(&real);
                values.map_or(true, |v| v.items.iter().any(|v| v.name == *name))
            }
            Entry::Key { .. } => !matches!(self.pc.tree(&real), Ok(None)),
        }
    }

    fn put(&mut self, entry: &Entry) {
        match entry {
            Entry::Value { key, name, value } => self.pc.value(key, name, value.clone()),
            Entry::Key { key, tree } => self.put_tree(key, tree),
        }
    }

    fn put_tree(&mut self, key: &RegKey, tree: &RegTree) {
        self.pc.key(key);
        for v in &tree.values {
            self.pc.value(key, &v.name, v.value.clone());
        }
        for sub in &tree.subkeys {
            self.put_tree(&key.child(&sub.name), sub);
        }
    }

    /// Whether a fix after `fix` took the same entry and still has it.
    fn later(&self, fix: usize, entry: &Entry) -> bool {
        let same = |(e, fate): &(Entry, Fate)| *fate == Fate::Kept && name(e) == name(entry);
        self.fixes[fix + 1..]
            .iter()
            .any(|f| f.entries.iter().any(same))
    }

    /// Undoes these fixes, the last first; of each all that is kept, or only `which`.
    fn undo(&mut self, runs: &[u64], which: Option<&[usize]>) -> Vec<(PutBack, Option<String>)> {
        let mut runs = runs.to_vec();
        runs.sort_unstable_by(|a, b| b.cmp(a));
        let mut all = Vec::new();
        for fix in runs.into_iter().map(|run| run as usize - 1) {
            let mut done = PutBack::default();
            for n in (0..self.fixes[fix].entries.len()).rev() {
                let (entry, fate) = self.fixes[fix].entries[n].clone();
                if fate != Fate::Kept || which.is_some_and(|w| !w.contains(&n)) {
                    continue;
                }
                if std::mem::take(&mut self.in_part) {
                    done.out.push((name(&entry), StaysOut::Partly));
                } else if self.later(fix, &entry) {
                    done.out.push((name(&entry), StaysOut::Later));
                } else if self.is_there(&entry) {
                    done.out.push((name(&entry), StaysOut::InPlace));
                } else {
                    self.put(&entry);
                    self.fixes[fix].entries[n].1 = Fate::Back;
                    done.back += 1;
                }
            }
            all.push((done, self.fixes[fix].file.clone()));
        }
        all
    }
}

impl Fixer for StandIn {
    fn off(&self) -> Option<&'static str> {
        self.off
    }

    fn pc(&self) -> Option<Box<dyn Pc + Send>> {
        let made_up = self.kept.borrow().pc.clone();
        (!self.real.get()).then(|| Box::new(made_up) as _)
    }

    fn past(&self) -> Box<dyn Cleaner> {
        Box::new(Earliers {
            kept: Rc::clone(&self.kept),
            news: VecDeque::new(),
        })
    }

    fn look(&mut self, order: u64, entries: Order) {
        self.file = None;
        self.order = Some((order, Ordered::Look(entries)));
    }

    fn back_up(&mut self, order: u64, entries: Order) {
        self.order = Some((order, Ordered::BackUp(entries)));
    }

    fn fix(&mut self, order: u64, entries: Order) {
        self.stopped = false;
        self.order = Some((order, Ordered::Fix(entries, Vec::new())));
    }

    fn undo(&mut self, order: u64, runs: Vec<u64>) {
        self.order = Some((order, Ordered::Undo(runs)));
    }

    fn stop(&mut self, order: u64) {
        self.stopped |= self.order.as_ref().is_some_and(|(n, _)| *n == order);
    }

    fn progress(&self) -> usize {
        match &self.order {
            Some((_, Ordered::Fix(_, became))) => became.len(),
            _ => 0,
        }
    }

    /// Each call deals with one entry of a fix; the other orders are answered at once.
    fn news(&mut self) -> Option<(u64, News)> {
        let (order, ordered) = self.order.take()?;
        let news = match ordered {
            Ordered::Look(entries) => News::Looked {
                entries: {
                    let kept = self.kept.borrow();
                    let judge = |f: &Finding| match self.no_way_back.contains(&f.data) {
                        true => Some(Became::Left(Why::NoWayBack)),
                        false => kept.judge(f),
                    };
                    entries.entries().iter().map(judge).collect()
                },
                file: FILE.into(),
            },
            Ordered::BackUp(entries) => {
                let all: Vec<&Entry> = entries.entries().iter().map(|f| &f.entry).collect();
                let file = match (self.no_file, backup::file(&all, &[])) {
                    (Some(why), _) => Err(why),
                    (None, Err(_)) => Err(NoFile::Name),
                    (None, Ok(_)) => Ok(FILE.to_owned()),
                };
                self.file = file.clone().ok();
                News::BackedUp(file)
            }
            Ordered::Fix(entries, mut became) => {
                if let Some(failed) = self.fails.get() {
                    return Some((order, News::Failed(failed)));
                }
                let holds = self.holds_at == Some(became.len());
                let next = entries.entries().get(became.len());
                match next.filter(|_| !self.stopped) {
                    Some(finding) => {
                        if !holds {
                            became.push(self.take_out(finding));
                        }
                        self.order = Some((order, Ordered::Fix(entries, became)));
                        return None;
                    }
                    None => News::Fixed(self.end(&entries, became)),
                }
            }
            Ordered::Undo(runs) => {
                let mut all = PutBack::default();
                for (done, _) in self.kept.borrow_mut().undo(&runs, None) {
                    all.back += done.back;
                    all.out.extend(done.out);
                }
                News::PutBack(all)
            }
        };
        Some((order, news))
    }
}

/// The panel's side of the same.
struct Earliers {
    kept: Rc<RefCell<Kept>>,
    news: VecDeque<(u64, clean::News)>,
}

impl Earliers {
    fn tell(&mut self, order: u64, news: clean::News) {
        self.news.push_back((order, news));
    }
}

impl Cleaner for Earliers {
    /// Fixes are ordered of the [`Fixer`], never here.
    fn look(&mut self, order: u64, _: Vec<Selected>) {
        self.tell(order, clean::News::Failed(clean::Failed::Inside));
    }

    fn clean(&mut self, order: u64, _: u64, _: How) {
        self.tell(order, clean::News::Failed(clean::Failed::Inside));
    }

    /// Each order is through at once.
    fn stop(&mut self, _: u64) {}

    fn undo(&mut self, order: u64, fixes: Vec<u64>) {
        let done = self.kept.borrow_mut().undo(&fixes, None);
        self.tell(order, clean::News::PutBack(told(&done)));
    }

    fn undo_some(&mut self, order: u64, fix: u64, which: Vec<usize>) {
        let done = self.kept.borrow_mut().undo(&[fix], Some(&which));
        self.tell(order, clean::News::PutBack(told(&done)));
    }

    /// Nothing is ever cut off here.
    fn put_back_anyway(&mut self, order: u64, _: Vec<CutFile>) {
        self.tell(order, clean::News::PutBack(clean::PutBack::default()));
    }

    fn delete_for_good(&mut self, order: u64, fixes: Vec<u64>) {
        let mut gone = Deleted::default();
        for fix in fixes {
            let entries = &mut self.kept.borrow_mut().fixes[fix as usize - 1].entries;
            for (_, fate) in entries.iter_mut().filter(|(_, f)| *f == Fate::Kept) {
                *fate = Fate::Deleted;
                gone.registry += 1;
            }
        }
        self.tell(order, clean::News::Deleted(gone));
    }

    fn ask_past(&mut self, order: u64) {
        let kept = self.kept.borrow();
        let of = |(n, f): (usize, &Earlier)| {
            let fates: Vec<Fate> = f.entries.iter().map(|(_, fate)| *fate).collect();
            (!fates.is_empty()).then(|| past(n as u64 + 1, f.at, &fates))
        };
        let all = kept.fixes.iter().enumerate().rev().filter_map(of).collect();
        drop(kept);
        self.tell(order, clean::News::Past(all));
    }

    fn ask_files(&mut self, order: u64, of: Of) {
        let Of::Clean(fix) = of else {
            return self.tell(order, clean::News::Failed(clean::Failed::Inside));
        };
        let file = |(entry, fate): &(Entry, Fate)| {
            let (key, value) = match entry {
                Entry::Value { key, name, .. } => (key, Some(name.clone())),
                Entry::Key { key, .. } => (key, None),
            };
            File {
                path: key.to_string(),
                value,
                registry: true,
                bytes: 0,
                fate: *fate,
            }
        };
        let all = self.kept.borrow().fixes[fix as usize - 1]
            .entries
            .iter()
            .map(file)
            .collect();
        self.tell(order, clean::News::Files(all));
    }

    fn progress(&self) -> Option<Progress> {
        None
    }

    fn news(&mut self) -> Option<(u64, clean::News)> {
        self.news.pop_front()
    }
}
