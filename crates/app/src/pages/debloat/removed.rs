//! The list of removed apps (#30): what became of each app just now, and the earlier removals from
//! the journal, each with whether it can be put back.

use mcl_changes::Back;
use mcl_debloat::apps::left_store;

use super::words;
use super::work::{At, Fate, Past, PastState, Stay, Today};
use crate::appicons::Known;
use crate::list::SortKey;
use crate::pages::table::{Col, Rows};

/// One app of the last removal, as it ended.
#[derive(Clone, Debug)]
pub struct Just {
    pub full_name: String,
    pub name: String,
    pub version: String,
    pub icon: Known,
    pub back: Option<Back>,
    pub family: String,
    pub fate: Fate,
    /// When, in milliseconds since 1970.
    pub time: u64,
}

/// What is known of an app in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Removed,
    /// Gone, whoever removed it.
    Gone,
    /// Gone, and not in the journal.
    Unwritten,
    NotKnown,
    /// Not known for a while, then found still there.
    Stayed,
    Returned,
    /// Putting it back was cut, and whether it is back isn't known yet.
    MaybeBack,
    /// It was removed, and is there again.
    Again,
    /// It was put back, and is gone again, whoever removed it.
    GoneAgain,
    Stays(Stay),
}

/// A row of the list.
#[derive(Clone, Debug)]
pub struct Entry {
    pub id: usize,
    pub name: String,
    pub version: String,
    pub icon: Known,
    pub what: What,
    /// When, as the list shows it, and to sort by.
    pub when: String,
    pub time: u64,
    /// Its place in the journal; none for one that has none.
    pub at: Option<At>,
    pub back: Option<Back>,
    pub family: String,
    /// The app was removed again after this: only its last removal can be taken back.
    pub older: bool,
    /// Windows couldn't say whether it is there now: nothing is said of that, nor done.
    pub unread: bool,
    /// Putting it back was tried, and the last try failed.
    pub refused: bool,
}

/// What a row says of an app in the journal, with its way back: what the journal has, compared with
/// what Windows says now.
fn seen(state: PastState, back: Option<Back>, today: Option<Today>) -> (What, Option<Back>, bool) {
    let unread = today == Some(Today::Unread);
    let what = match (state, today) {
        (PastState::NotKnown, _) => return (What::NotKnown, back, false),
        (PastState::MaybeBack, _) => return (What::MaybeBack, back, false),
        (PastState::Returned, Some(Today::Gone(way))) => return (What::GoneAgain, way, false),
        // Our own request may have done it after all.
        (PastState::Stayed, Some(Today::Gone(way))) => return (What::Gone, way, false),
        (PastState::Returned, _) => What::Returned,
        (PastState::Stayed, _) => What::Stayed,
        (_, Some(Today::There)) => What::Again,
        // The way back there is now, not the one there was on the day of the removal.
        (PastState::Removed, Some(Today::Gone(way))) => return (What::Removed, way, false),
        (PastState::Gone, Some(Today::Gone(way))) => return (What::Gone, way, false),
        (PastState::Removed, _) => What::Removed,
        (PastState::Gone, _) => What::Gone,
    };
    (what, back, unread)
}

impl Entry {
    /// "Removed", "Stays: it is open".
    fn short(&self) -> &'static str {
        match &self.what {
            What::Removed => "Removed",
            What::Gone if self.unread => "Was gone",
            What::Gone => "Is gone",
            What::Unwritten => "Gone, not recorded",
            What::NotKnown => "Not known yet",
            What::Stayed => "Not removed",
            What::Returned => "Put back",
            What::MaybeBack => "Maybe put back",
            What::Again => "Installed again",
            What::GoneAgain => "Gone again",
            What::Stays(why) => words::stays_short(why),
        }
    }

    /// What there is to say of it, in whole sentences.
    pub fn sentence(&self) -> String {
        let name = &self.name;
        let gone = |start: &str| {
            let (package, by) = self.family.rsplit_once('_').unwrap_or_default();
            let left = left_store(package, by);
            let back = match self.back {
                Some(Back::Here | Back::Store) if self.refused => words::REFUSED.to_owned(),
                Some(back) => words::came_back(back, left),
                None => words::NOT_SAID_KEPT.to_owned(),
            };
            format!("{name} {start}. {back}")
        };
        match &self.what {
            What::Removed | What::Gone | What::GoneAgain if self.older => {
                format!("{name} was removed, and removed again later: see its newer row.")
            }
            What::Removed | What::Gone | What::Stayed | What::Returned if self.unread => {
                let was = match self.what {
                    What::Removed => "was removed",
                    What::Gone => "was found gone later, whoever removed it",
                    What::Stayed => "was still there when it was last looked at",
                    _ => "was put back",
                };
                format!("{name} {was}. {}", words::NOT_LOOKED)
            }
            What::Removed => gone("was removed"),
            What::Gone => gone("is gone: it was found so later, whoever removed it"),
            What::Unwritten => {
                let store = match self.back {
                    Some(Back::Store) => " The Microsoft Store may still have it.",
                    _ => "",
                };
                format!(
                    "{name} is gone, but that couldn't be written down, so it can't be put back \
                     from here.{store}"
                )
            }
            What::NotKnown => format!(
                "Windows hasn't said yet whether it removed {name}, and may still do it. Until \
                 that is known it can't be put back. Open this list again in ten minutes: if it is \
                 still there then, and Windows isn't at work on it, it wasn't removed."
            ),
            What::Stayed => format!(
                "{name} wasn't removed: Windows never said that it did, and it was still there \
                 well after."
            ),
            What::Returned => format!("{name} was put back, without the data it had."),
            What::MaybeBack => format!(
                "Mister Cleaner ended while it put {name} back, and whether it is back isn't known \
                 yet. Open this list again to look once more."
            ),
            What::Again => format!("{name} was removed, and is installed again."),
            What::GoneAgain => gone("was put back, and is gone again, whoever removed it"),
            What::Stays(why) => format!("{name}: {}", words::stays(why)),
        }
    }

    fn gone(&self) -> bool {
        matches!(self.what, What::Removed | What::Gone | What::GoneAgain) && !self.unread
    }

    /// "Put back" is worth a try.
    pub fn can_return(&self) -> bool {
        let known = matches!(self.back, Some(Back::Here | Back::Store));
        self.gone() && known && !self.older && self.at.is_some()
    }

    /// Its page in the Microsoft Store; none for an app that isn't from there, or whose name isn't
    /// one (the journal is a file any program of the account can write).
    pub fn store_page(&self) -> Option<String> {
        let gone = self.gone() || self.what == What::Unwritten;
        // Without a word from Windows that it keeps the files, the Store is the way that is left.
        let store = self.back == Some(Back::Store) || self.gone() && self.back.is_none();
        (gone && store).then(|| store_page(&self.family)).flatten()
    }
}

/// The page of the app family `family` in the Microsoft Store; none for what isn't a family's name.
pub fn store_page(family: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let named = !family.is_empty() && family.len() <= 100 && family.chars().all(plain);
    named.then(|| format!("ms-windows-store://pdp/?PFN={family}"))
}

/// The numbers of the headings.
const JUST_NOW: usize = 0;
const EARLIER: usize = 1;
pub const FIRST: usize = 100;

/// The rows as they are shown.
#[derive(Default)]
pub struct List {
    pub ids: Vec<usize>,
    pub levels: Vec<u8>,
    entries: Vec<Entry>,
}

impl List {
    /// The apps of the last removal, then those of the journal that aren't among them. `there`: the
    /// family names of the apps this account has now.
    pub fn new(
        just: &[Just],
        past: &[Past],
        there: &dyn Fn(&str) -> bool,
        when: &dyn Fn(u64) -> String,
        icon: &dyn Fn(&Past) -> Known,
    ) -> List {
        let mut entries: Vec<Entry> = Vec::new();
        let of = |p: Option<&Past>, state: PastState, family: &str, back: Option<Back>| {
            let state = p.map_or(state, |p| p.state);
            // The page's own list has it: put there from the Store, or by a new Windows.
            let today = match !family.is_empty() && there(family) {
                true => Some(Today::There),
                false => p.map(|p| p.today),
            };
            seen(state, back, today)
        };
        let at = |at: At| past.iter().find(|p| p.at == at);
        for j in just {
            let known = |place: At, state| (Some(place), of(at(place), state, &j.family, j.back));
            let (at, (what, back, unread)) = match &j.fate {
                Fate::Removed(at) => known(*at, PastState::Removed),
                Fate::NotKnown(at) => known(*at, PastState::NotKnown),
                Fate::Unwritten => (None, (What::Unwritten, j.back, false)),
                Fate::Stays(why) => (None, (What::Stays(why.clone()), j.back, false)),
            };
            entries.push(Entry {
                id: FIRST + entries.len(),
                name: j.name.clone(),
                version: j.version.clone(),
                icon: j.icon.clone(),
                what,
                when: when(j.time),
                time: j.time,
                at,
                back,
                family: j.family.clone(),
                older: false,
                unread,
                refused: at
                    .and_then(|a| past.iter().find(|p| p.at == a))
                    .is_some_and(|p| p.refused),
            });
        }
        let now = entries.len();
        for p in past {
            if entries[..now].iter().any(|e| e.at == Some(p.at)) {
                continue;
            }
            let family = p.info.family.clone().unwrap_or_default();
            let (what, back, unread) = of(Some(p), p.state, &family, Some(p.info.back));
            entries.push(Entry {
                id: FIRST + entries.len(),
                name: p.info.name.clone(),
                version: p.info.version.clone(),
                icon: icon(p),
                what,
                when: when(p.time),
                time: p.time,
                at: Some(p.at),
                back,
                family,
                older: false,
                unread,
                refused: p.refused,
            });
        }
        // The newest of a family by its place in the journal.
        let removals = entries.iter().filter(|e| e.what != What::Stayed);
        let places = removals.map(|e| (e.family.clone(), e.at));
        let places: Vec<(String, Option<At>)> = places.collect();
        for e in &mut entries {
            let newer = |(family, at): &(String, Option<At>)| *family == e.family && *at > e.at;
            e.older = e.at.is_some() && !e.family.is_empty() && places.iter().any(newer);
        }
        let (mut ids, mut levels) = (Vec::new(), Vec::new());
        for (heading, part) in [(JUST_NOW, &entries[..now]), (EARLIER, &entries[now..])] {
            if !part.is_empty() {
                ids.push(heading);
                levels.push(0);
                ids.extend(part.iter().map(|e| e.id));
                levels.extend(part.iter().map(|_| 1));
            }
        }
        List {
            ids,
            levels,
            entries,
        }
    }

    pub fn entry(&self, id: usize) -> Option<&Entry> {
        self.entries.get(id.checked_sub(FIRST)?)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// "2 removed, 1 stays", of the last removal.
    pub fn summary(&self) -> String {
        let last = self.ids.iter().position(|id| *id == EARLIER);
        let just = match self.ids.first() {
            Some(&JUST_NOW) => &self.ids[..last.unwrap_or(self.ids.len())],
            _ => &[],
        };
        let of = |f: &dyn Fn(&What) -> bool| {
            let rows = just.iter().filter_map(|id| self.entry(*id));
            rows.filter(|e| f(&e.what)).count()
        };
        let all = [
            (of(&|w| *w == What::Removed), "removed"),
            (of(&|w| *w == What::Gone), "gone"),
            (of(&|w| *w == What::GoneAgain), "gone again"),
            (of(&|w| *w == What::Unwritten), "gone, not recorded"),
            (
                of(&|w| matches!(w, What::NotKnown | What::MaybeBack)),
                "not known yet",
            ),
            (of(&|w| *w == What::Returned), "put back"),
            (of(&|w| *w == What::Again), "installed again"),
            (
                of(&|w| matches!(w, What::Stays(Stay::Gone))),
                "already gone",
            ),
            (
                of(&|w| match w {
                    What::Stays(why) => *why != Stay::Gone,
                    w => *w == What::Stayed,
                }),
                "not removed",
            ),
        ];
        let said: Vec<String> = (all.iter())
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| format!("{n} {what}"))
            .collect();
        match said.is_empty() {
            true => "The apps Mister Cleaner removed for this account.".to_owned(),
            false => format!("Just now: {}.", said.join(", ")),
        }
    }
}

pub const COLS: [Col; 4] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("Version", 105.0),
    Col::new("What happened", 170.0),
    Col::new("When", 120.0),
];

impl Rows for List {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(e) = self.entry(id) else {
            return match id {
                JUST_NOW => "Just now",
                _ => "Earlier",
            }
            .to_owned();
        };
        match col {
            0 => e.name.clone(),
            1 => e.version.clone(),
            2 => e.short().to_owned(),
            _ => e.when.clone(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.entry(id), col) {
            (None, _) => SortKey::Missing,
            (Some(e), 3) => SortKey::Num(e.time as f64),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        match self.entry(id) {
            Some(e) => format!(
                "{}, version: {}, {}, {}",
                e.name,
                e.version,
                e.short(),
                e.when
            ),
            None => self.cell(id, 0),
        }
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.entry(id).map(|e| &e.icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.entry(id)
            .is_some_and(|e| matches!(e.what, What::Returned | What::Again))
    }

    fn note(&self, id: usize) -> Option<String> {
        self.entry(id).map(Entry::sentence)
    }
}
