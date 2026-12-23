//! A stand-in for the change engine, on the made-up PC: what the page is tried and shown with.
//! It judges with the real rules and writes nothing, no file either.

use mcl_changes::{RegKey, RegTree};
use mcl_registry::fake::FakePc;
use mcl_registry::{Again, Entry, Finding, Pc, again, backup};

use super::{Became, Ended, Failed, Fixed, Fixer, News, Order, PutBack, StaysOut, Why, name};

/// The backup file's name, always the same.
pub const FILE: &str = "mistercleaner_20261224_0930.reg";

pub struct StandIn {
    pub pc: FakePc,
    /// Entries that Windows doesn't let go, by their data.
    pub refused: Vec<String>,
    /// Fixes nothing, and says so.
    pub off: Option<&'static str>,
    pub no_file: bool,
    /// Why a fix isn't even started.
    pub fails: Option<Failed>,
    /// Something puts the first fixed entry back by itself.
    pub in_the_way: bool,
    /// A fix waits before this entry: for pictures.
    pub holds_at: Option<usize>,
    order: Option<(u64, Ordered)>,
    /// What each fix took out, by its number less one.
    runs: Vec<Vec<Entry>>,
    stopped: bool,
}

enum Ordered {
    Look(Order),
    BackUp(Order),
    Fix(Order, Vec<Became>),
    Undo(Vec<u64>),
}

impl StandIn {
    pub fn new(pc: FakePc) -> StandIn {
        StandIn {
            pc,
            refused: Vec::new(),
            off: None,
            no_file: false,
            fails: None,
            in_the_way: false,
            holds_at: None,
            order: None,
            runs: Vec::new(),
            stopped: false,
        }
    }

    fn judge(&self, finding: &Finding) -> Option<Became> {
        match again(&self.pc, finding) {
            Again::Same => None,
            Again::Changed => Some(Became::Left(Why::Changed)),
            Again::Gone => Some(Became::Gone),
            Again::Unread => Some(Became::Left(Why::Unread)),
        }
    }

    fn take_out(&mut self, finding: &Finding) -> Became {
        if let Some(became) = self.judge(finding) {
            return became;
        }
        if self.refused.contains(&finding.data) {
            return Became::Left(Why::Refused);
        }
        match &finding.entry {
            Entry::Value { key, name, .. } => self.pc.remove_value(key, name),
            Entry::Key { key, .. } => self.pc.remove(key),
        }
        Became::Fixed
    }

    fn is_there(&self, entry: &Entry) -> bool {
        match entry {
            Entry::Value { key, name, .. } => {
                let values = self.pc.values(key);
                values.is_ok_and(|v| v.items.iter().any(|v| v.name == *name))
            }
            Entry::Key { key, .. } => !matches!(self.pc.tree(key), Ok(None)),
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

    fn undone(&mut self, runs: &[u64]) -> PutBack {
        let mut done = PutBack::default();
        for run in runs.iter().rev() {
            let Some(kept) = self.runs.get_mut(*run as usize - 1) else {
                continue;
            };
            for entry in std::mem::take(kept).into_iter().rev() {
                if self.is_there(&entry) {
                    done.out.push((name(&entry), StaysOut::InPlace));
                } else {
                    self.put(&entry);
                    done.back += 1;
                }
            }
        }
        done
    }

    fn end(&mut self, order: &Order, mut became: Vec<Became>) -> Fixed {
        let ended = (became.len() < order.entries().len()).then_some(Ended::Stopped);
        became.resize(order.entries().len(), Became::NotReached);
        let pairs = order.entries().iter().zip(&became);
        let out = pairs.filter(|(_, b)| **b == Became::Fixed);
        let kept: Vec<Entry> = out.map(|(f, _)| f.entry.clone()).collect();
        if let Some(first) = kept.first().filter(|_| self.in_the_way) {
            self.put(first);
        }
        self.runs.push(kept);
        Fixed {
            run: self.runs.len() as u64,
            became,
            ended,
        }
    }
}

impl Fixer for StandIn {
    fn off(&self) -> Option<&'static str> {
        self.off
    }

    fn pc(&self) -> Option<Box<dyn Pc + Send>> {
        Some(Box::new(self.pc.clone()))
    }

    fn look(&mut self, order: u64, entries: Order) {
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
                entries: entries.entries().iter().map(|f| self.judge(f)).collect(),
                file: FILE.into(),
            },
            Ordered::BackUp(entries) => {
                let all: Vec<&Entry> = entries.entries().iter().map(|f| &f.entry).collect();
                let whole = !self.no_file && backup::file(&all, &[]).is_ok();
                News::BackedUp(whole.then(|| FILE.into()))
            }
            Ordered::Fix(entries, mut became) => {
                if let Some(failed) = self.fails {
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
            Ordered::Undo(runs) => News::PutBack(self.undone(&runs)),
        };
        Some((order, news))
    }
}
