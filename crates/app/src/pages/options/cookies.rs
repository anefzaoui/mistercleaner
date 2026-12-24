//! Options > Cookies: which sites have cookies in the browsers of this account, and the ones to keep.
//!
//! The browsers' files are read when the page opens and with F5, on a thread of its own: the sites'
//! names and how many cookies each has, never what is in a cookie.

use std::time::{Duration, Instant};

use egui::{Id, Key, Rect, Ui, pos2, vec2};
use mcl_lists::cookies::{Found, NotRead};
use mcl_lists::{Entry, List, Site};

use super::demo;
use super::exclude::unknown;
use super::lists::State;
use super::parts::{self, H, Line, Lines};
use crate::appicons::{Kind, Known};
use crate::pages::heading;
use crate::pages::table::Col;
use crate::tools::reading::{News, Reading, Stands, THREADS};

const FOUND: [Col; 3] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Site", 400.0)
    },
    Col {
        right: true,
        ..Col::new("Cookies", 60.0)
    },
    Col::new("Browsers", 110.0),
];

const KEPT: [Col; 1] = [Col {
    icon: true,
    fill: true,
    ..Col::new("Site", 400.0)
}];

#[derive(Default)]
pub struct Page {
    found: Option<Found>,
    left: Lines,
    right: Lines,
    /// What the rows on the left are of, by place, and what both were made from.
    offered: Vec<Site>,
    made_of: Option<(List<Site>, String)>,
    reading: Option<Reading<Found, ()>>,
    stands: Option<Stands>,
    search: String,
    typed: String,
    said: String,
    seen: Option<u64>,
}

/// The sites, from the account's own browser files.
fn read() -> Result<Found, String> {
    let account = crate::cleaning::account::Account::current();
    let own = account.protected.as_ref().map_err(|e| e.to_string())?;
    let defs = &mcl_cleaners::definitions().items;
    let files = mcl_lists::cookies::files(defs, &account.env, &*account.registry, own)
        .map_err(|e| e.to_string())?;
    let found = mcl_lists::cookies::found(&files, &|| true);
    // How many, never which.
    tracing::info!(
        "Cookies: {} files, {} sites, {} browsers with a file that wasn't read",
        files.len(),
        found.sites.len(),
        found.not_read.len()
    );
    Ok(found)
}

/// A browser's icon, by its name.
fn browser(name: &str) -> Known {
    let program = match name {
        "Microsoft Edge" => Some("msedge.exe"),
        "Google Chrome" => Some("chrome.exe"),
        "Firefox" => Some("firefox.exe"),
        "Brave" => Some("brave.exe"),
        "Opera" => Some("opera.exe"),
        "Vivaldi" => Some("vivaldi.exe"),
        "Internet Explorer" => Some("iexplore.exe"),
        _ => None,
    };
    Known {
        name: name.to_owned(),
        kind: Kind::Browser,
        app_path: program.map(str::to_owned),
        ..Known::default()
    }
}

/// Why some browsers' cookies aren't on the list.
fn not_read(all: &[(String, NotRead)]) -> Option<String> {
    let of = |want: fn(NotRead) -> bool| -> Vec<&str> {
        let mut names: Vec<&str> = all
            .iter()
            .filter(|(_, why)| want(*why))
            .map(|(name, _)| name.as_str())
            .collect();
        names.dedup();
        names
    };
    let open = of(|why| why == NotRead::InUse);
    let other = of(|why| why != NotRead::InUse);
    let mut said = Vec::new();
    if !open.is_empty() {
        said.push(format!(
            "Close {} and press F5 to see its cookies too.",
            open.join(" and ")
        ));
    }
    if !other.is_empty() {
        said.push(format!("Not read: {}.", other.join(", ")));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

impl Page {
    fn update(&mut self, ui: &Ui, list: &List<Site>, made_up: Option<&str>) {
        let frame = ui.ctx().cumulative_frame_nr();
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        self.seen = Some(frame);
        let asked = ui.input(|i| i.key_pressed(Key::F5));
        let mut fresh = false;
        if (opened || asked) && self.reading.is_none() {
            // The app's own tests never read this PC's browsers.
            if let Some(which) = made_up.or(cfg!(test).then_some("1")) {
                (self.found, self.stands) = match which {
                    "empty" => (Some(Found::default()), Some(Stands::Done)),
                    "reading" => (None, Some(Stands::Reading)),
                    "late" => (None, Some(Stands::Late)),
                    _ => (Some(demo::found()), Some(Stands::Done)),
                };
            } else {
                let ctx = ui.ctx().clone();
                let work = |tell: &dyn Fn(News<Found, ()>) -> bool| match read() {
                    Ok(found) => {
                        tell(News::Rows(found));
                    }
                    // The page says that it couldn't be read; caught.rs has it for a failure.
                    Err(why) => {
                        tracing::warn!("Cookies: the browsers' files weren't looked for: {why}");
                    }
                };
                self.reading = Reading::start(&THREADS, Instant::now(), work, move || {
                    ctx.request_repaint();
                });
                self.stands = Some(match self.reading {
                    Some(_) => Stands::Reading,
                    None => Stands::Late,
                });
            }
            fresh = true;
        }
        if let Some(reading) = &mut self.reading {
            let (news, stands) = reading.look(Instant::now());
            for n in news {
                if let News::Rows(found) = n {
                    self.found = Some(found);
                    fresh = true;
                }
            }
            self.stands = Some(stands);
            if stands == Stands::Reading {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            } else {
                self.reading = None;
            }
        }
        let now = (list.clone(), self.search.trim().to_lowercase());
        if fresh || self.made_of.as_ref() != Some(&now) {
            self.rows(&now.0, &now.1);
            self.made_of = Some(now);
        }
    }

    /// Both lists' rows: a site to keep isn't offered on the left too.
    fn rows(&mut self, kept: &List<Site>, search: &str) {
        let none = Found::default();
        let found = self.found.as_ref().unwrap_or(&none);
        let offered: Vec<_> = found
            .sites
            .iter()
            .filter(|s| !kept.known().any(|k| *k == s.site))
            .filter(|s| s.site.name().contains(search) || s.site.shown().contains(search))
            .collect();
        self.offered = offered.iter().map(|s| s.site.clone()).collect();
        let browsers = |s: &[String]| s.first().map_or_else(|| browser(""), |b| browser(b));
        self.left.set(
            offered
                .iter()
                .map(|s| Line {
                    key: s.site.name().to_owned(),
                    cells: vec![s.site.shown(), s.cookies.to_string(), s.browsers.join(", ")],
                    number: Some((1, s.cookies)),
                    icon: browsers(&s.browsers),
                    ..Line::default()
                })
                .collect(),
        );
        let right = kept.0.iter().map(|e| match e {
            Entry::Known(site) => {
                let on = found.sites.iter().find(|s| s.site == *site);
                Line {
                    key: site.name().to_owned(),
                    cells: vec![site.shown()],
                    icon: browsers(on.map_or(&[][..], |s| &s.browsers)),
                    ..Line::default()
                }
            }
            Entry::Unknown(_) | Entry::NoList(_) => {
                let mut line = unknown(e, "Every cookie stays while this entry is here");
                line.cells = vec![format!("Can't be read: {}", line.cells[1])];
                line
            }
        });
        self.right.set(right.collect());
    }

    /// What stands in place of the rows on the left.
    fn message(&self) -> &'static str {
        match self.stands {
            None | Some(Stands::Reading) => "Reading the browsers' cookies…",
            Some(Stands::Late) => "Windows didn't answer in time. Press F5 to try again.",
            Some(Stands::Failed) => "The cookies couldn't be read. Press F5 to try again.",
            Some(Stands::Done) if self.found.is_none() => {
                "The cookies couldn't be looked for. The log says why."
            }
            Some(Stands::Done) if !self.search.trim().is_empty() => "No site with these letters.",
            Some(Stands::Done) => "No other site has cookies.",
        }
    }
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State, made_up: Option<&str>) {
    heading(
        ui,
        r,
        "Cookies",
        "Choose the sites whose cookies stay, such as the ones you want to stay signed in to.",
    );
    let list = &mut st.saved.lists.cookies;
    let page = &mut st.cookies;
    page.update(ui, list, made_up);
    let id = Id::unique("options-cookies");
    let (left, right) = (r.left() + 16.0, r.right() - 16.0);
    let bottom = r.bottom() - 128.0;
    // The left list has more to show.
    let middle = left + ((right - left - 56.0) * 0.6).floor();
    let mut changed = false;

    let top = r.top() + 64.0;
    parts::label(
        ui,
        id.with("left-name"),
        pos2(left, top),
        "Cookies in your browsers",
        false,
    );
    parts::label(
        ui,
        id.with("right-name"),
        pos2(middle + 56.0, top),
        "Cookies to keep",
        false,
    );
    let y = top + 20.0;
    let search = Rect::from_min_max(pos2(left, y), pos2(middle, y + H));
    parts::field(
        ui,
        id.with("search"),
        search,
        &mut page.search,
        "Search the sites",
        "Search",
    );
    let add = Rect::from_min_max(pos2(right - 60.0, y), pos2(right, y + H));
    let typed = Rect::from_min_max(pos2(middle + 56.0, y), pos2(add.left() - 8.0, y + H));
    let enter = parts::field(
        ui,
        id.with("typed"),
        typed,
        &mut page.typed,
        "A site to keep",
        "example.com",
    );
    if parts::push(ui, add, "Add", false, None) || enter {
        match Site::new(&page.typed) {
            Err(why) => page.said = why.says().to_owned(),
            Ok(site) => {
                page.said.clear();
                page.typed.clear();
                match list.add(site) {
                    Ok(()) => changed = true,
                    Err(why) => page.said = why.to_owned(),
                }
            }
        }
    }

    let y = y + H + 8.0;
    let frame = Rect::from_min_max(pos2(left, y), pos2(middle, bottom));
    let message = page.message();
    page.left.show(
        ui,
        id.with("found"),
        frame,
        "Sites with cookies",
        &FOUND,
        message,
    );
    let frame = Rect::from_min_max(pos2(middle + 56.0, y), pos2(right, bottom));
    let nothing = "No site's cookies are kept.";
    let key = page
        .right
        .show(ui, id.with("kept"), frame, "Sites to keep", &KEPT, nothing);

    // Between the two.
    let (from, back) = (page.left.selected(), page.right.selected());
    let at = |n: f32| Rect::from_min_size(pos2(middle + 8.0, y + 60.0 + 34.0 * n), vec2(40.0, H));
    let why = from
        .is_empty()
        .then_some("Select a site in the left list first.");
    if parts::push(ui, at(0.0), "Keep", false, why) {
        for place in from {
            if let Some(site) = page.offered.get(place) {
                match list.add(site.clone()) {
                    Ok(()) => changed = true,
                    Err(why) => page.said = why.to_owned(),
                }
            }
        }
    }
    let why = back
        .is_empty()
        .then_some("Select a site in the right list first.");
    let drop = parts::push(ui, at(1.0), "Drop", false, why);
    if (drop || key) && !back.is_empty() {
        list.remove(&back);
        changed = true;
    }

    let width = right - left;
    let mut y = bottom + 10.0;
    let unread = page.found.as_ref().and_then(|f| not_read(&f.not_read));
    if let Some(said) = (!page.said.is_empty())
        .then(|| page.said.clone())
        .or(unread)
    {
        y = parts::lines(ui, id.with("said"), pos2(left, y), width, &said, false) + 6.0;
    }
    let said = "Mister Cleaner can't take single cookies out of a browser's file yet. So a browser that \
                has a cookie to keep keeps all of its cookies; the others lose theirs when their \
                Cookies are ticked in Custom Clean.";
    parts::lines(ui, id.with("how"), pos2(left, y), width, said, true);
    if changed {
        ui.ctx().request_repaint();
        st.lists_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(lines: &[Line], col: usize) -> Vec<&str> {
        lines.iter().map(|l| l.cells[col].as_str()).collect()
    }

    #[test]
    fn a_kept_site_stands_on_the_right_only_and_the_search_narrows_the_left() {
        let mut page = Page {
            found: Some(demo::found()),
            ..Page::default()
        };
        let kept = demo::saved("1").lists.cookies;
        page.rows(&kept, "");
        assert_eq!(page.right.len(), 3);
        assert_eq!(page.left.len(), 6);
        assert!(!page.offered.iter().any(|s| s.name() == "bank.example"));
        page.rows(&kept, "example.net");
        let names: Vec<&str> = page.offered.iter().map(Site::name).collect();
        assert_eq!(names, ["ads.example.net", "tracker.example.net"]);
        let line = unknown(&Entry::<Site>::Unknown(serde_json::json!(7)), "x");
        assert_eq!(cells(&[line], 1), ["7"]);
    }

    #[test]
    fn a_browser_in_use_is_named_with_what_to_do() {
        let said = not_read(&[
            ("Brave".into(), NotRead::InUse),
            ("Firefox".into(), NotRead::NotUnderstood),
        ]);
        assert_eq!(
            said.unwrap(),
            "Close Brave and press F5 to see its cookies too. Not read: Firefox."
        );
        assert_eq!(not_read(&[]), None);
    }
}
