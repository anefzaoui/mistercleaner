//! The whole window for people who use a screen reader or only the keys (#221), page by page and
//! with made-up data: the tree of names, roles and states the app hands to Windows is held against
//! what is drawn, and Tab is walked round. No screen reader runs here: what one makes of the tree
//! is for a person to hear.
//!
//! System Info's pages that read this PC by themselves aren't opened: every category is checked
//! with made-up facts in facts/access_tests.rs.

use std::collections::HashMap;

use egui::accesskit::{Action, Live, Node, NodeId, Role};
use egui::{Event, Id, Key, Modifiers, Pos2, Rect, Shape, pos2, vec2};

use super::*;
use crate::cleaning::Run;
use crate::cleaning::task::{Finding, Report};
use crate::list;

/// What is known to be missing on pages that are being rewritten: the page, the kind of fault and
/// exactly what has it. The change that repairs one takes its line out: a line that isn't needed
/// any more fails the test, so that the fault can't come back unseen.
const KNOWN: &[(&str, &str, &str)] = &[
    // Custom Clean's tabs, its buttons and the panel's words.
    ("custom", "unsaid", "Windows"),
    ("custom", "unsaid", "Applications"),
    ("custom", "unsaid", "Analyze"),
    ("custom", "unsaid", "Run Cleaner"),
    ("custom", "unsaid", "Run Cleaner isn't available yet."),
    (
        "custom",
        "unsaid",
        "Pick what to clean on the left, then click Analyze.",
    ),
    (
        "custom",
        "unsaid",
        "Analyze only looks: it lists what could be cleaned and deletes nothing.",
    ),
    ("custom", "no name", r#"Unknown showing "Windows""#),
    ("custom", "no name", r#"Unknown showing "Applications""#),
    ("custom", "no name", r#"Unknown showing "Analyze""#),
    ("custom", "no mark", r#"Unknown showing "Windows""#),
    ("custom", "no mark", r#"Unknown showing "Applications""#),
    ("custom", "no mark", r#"Unknown showing "Analyze""#),
    // The same page with Analyze's results.
    ("custom results", "unsaid", "Windows"),
    ("custom results", "unsaid", "Applications"),
    ("custom results", "unsaid", "Analyze"),
    ("custom results", "unsaid", "Run Cleaner"),
    (
        "custom results",
        "unsaid",
        "Run Cleaner isn't available yet.",
    ),
    ("custom results", "unsaid", "100%"),
    (
        "custom results",
        "unsaid",
        "Analysis done: 6 files to clean, 4.0 KB, in 1.0 s.",
    ),
    (
        "custom results",
        "unsaid",
        "Nothing was deleted: Analyze only looks, and Run Cleaner isn't available yet.",
    ),
    ("custom results", "no name", r#"Unknown showing "Windows""#),
    (
        "custom results",
        "no name",
        r#"Unknown showing "Applications""#,
    ),
    ("custom results", "no name", r#"Unknown showing "Analyze""#),
    ("custom results", "no mark", r#"Unknown showing "Windows""#),
    (
        "custom results",
        "no mark",
        r#"Unknown showing "Applications""#,
    ),
    ("custom results", "no mark", r#"Unknown showing "Analyze""#),
    // Registry's select-all box and its two buttons.
    ("registry", "unsaid", "Scan for Issues"),
    ("registry", "unsaid", "Fix selected Issues..."),
    ("registry", "no name", "Unknown at (344, 127)"),
    (
        "registry",
        "no name",
        r#"Unknown showing "Scan for Issues""#,
    ),
    ("registry", "no mark", "Unknown at (344, 127)"),
    (
        "registry",
        "no mark",
        r#"Unknown showing "Scan for Issues""#,
    ),
    // Pages that aren't built yet.
    ("health", "unsaid", "Health Check"),
    (
        "health",
        "unsaid",
        "Check your PC's privacy, space, speed and security in one go.",
    ),
    (
        "tools/uninstall",
        "unsaid",
        "Placeholder: nothing listed yet.",
    ),
    (
        "tools/uninstall",
        "off without why",
        r#"Button "Uninstall""#,
    ),
    (
        "tools/updater",
        "unsaid",
        "Placeholder: nothing listed yet.",
    ),
    ("tools/updater", "off without why", r#"Button "Update""#),
    (
        "tools/plugins",
        "unsaid",
        "Placeholder: nothing listed yet.",
    ),
    ("tools/plugins", "off without why", r#"Button "Disable""#),
    (
        "tools/restore",
        "unsaid",
        "Placeholder: nothing listed yet.",
    ),
    ("tools/restore", "off without why", r#"Button "Remove""#),
    (
        "tools/analyzer",
        "unsaid",
        "Placeholder: this tool's options come here.",
    ),
    ("tools/analyzer", "off without why", r#"Button "Search""#),
    (
        "tools/duplicates",
        "unsaid",
        "Placeholder: this tool's options come here.",
    ),
    ("tools/duplicates", "off without why", r#"Button "Search""#),
    (
        "tools/wiper",
        "unsaid",
        "Placeholder: this tool's options come here.",
    ),
    ("tools/wiper", "off without why", r#"Button "Wipe""#),
    // Startup's kinds of entry are tabs that say "pressed" in place of "selected".
    ("tools/startup", "no state", r#"Tab "Windows""#),
    ("tools/startup", "no state", r#"Tab "Scheduled Tasks""#),
    ("tools/startup", "no state", r#"Tab "Context Menu""#),
    ("tools/startup", "no state", r#"Tab "Windows Services""#),
    // Said in plain words instead: a row is on or off, and its place is what it means.
    ("tools/startup", "unsaid", "Yes"),
    ("tools/startup", "unsaid", "No"),
    ("tools/startup", "unsaid", "HKCU:Run"),
    ("tools/startup", "unsaid", "HKCU:RunOnce"),
    ("tools/startup", "unsaid", "Startup User"),
    ("tools/startup", "unsaid", "HKLM:Run"),
    ("tools/startup", "unsaid", "HKLM:Run32"),
    ("tools/startup", "unsaid", "Startup Common"),
];

/// The window, run frame by frame without a screen.
struct Window {
    app: App,
    ctx: egui::Context,
    nodes: HashMap<NodeId, Node>,
    /// Every word drawn, and a point inside its first letters.
    words: Vec<(String, Pos2)>,
    marks: Vec<Rect>,
}

impl Window {
    fn open(section: Section, page: Option<&str>) -> Window {
        let start = Some((section, page.map(str::to_owned)));
        let mut app = App::new(start, theme::Choice::Light);
        app.state = pages::PageState {
            theme: theme::Choice::Light,
            ..pages::PageState::made_up()
        };
        app.sys = ("Windows 11 Pro".into(), "Example CPU, 32 GB RAM".into());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut w = Window {
            app,
            ctx,
            nodes: HashMap::new(),
            words: Vec::new(),
            marks: Vec::new(),
        };
        w.frame(vec![]);
        w.frame(vec![]);
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        let size = vec2(m::CLIENT_W, m::CLIENT_H);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let mut out = self.ctx.run_ui(input, |ui| self.app.window(ui));
        out.textures_delta.clear();
        let update = out.platform_output.accesskit_update.expect("a tree");
        self.nodes = update.nodes.into_iter().collect();
        self.marks = list::marks(&out.shapes);
        self.words = text::take_drawn()
            .into_iter()
            .map(|d| (d.text, d.pos + vec2(2.0, d.style.px as f32 / 2.0)))
            .collect();
        for shape in &out.shapes {
            words_in(&shape.shape, shape.clip_rect, &mut self.words);
        }
    }

    /// A key pressed, and the frame after it, in which what it did shows.
    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![
            Event::ModifiersChanged(modifiers),
            Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn focused(&self) -> Option<Id> {
        self.ctx.memory(|m| m.focused())
    }

    /// Where Tab (or Shift+Tab) stops, once round from where the keys are first found.
    fn round(&mut self, modifiers: Modifiers) -> Vec<Id> {
        let mut stops: Vec<Id> = Vec::new();
        for _ in 0..200 {
            self.press(Key::Tab, modifiers);
            let Some(at) = self.focused() else {
                continue;
            };
            if stops.first() == Some(&at) {
                return stops;
            }
            assert!(!stops.contains(&at), "a trap: {}", self.told(at));
            stops.push(at);
        }
        panic!("Tab never comes round: {} stops", stops.len());
    }

    /// How a control is told, for a message.
    fn told(&self, id: Id) -> String {
        match self.nodes.get(&id.accesskit_id()) {
            Some(n) => self.what(n),
            None => format!("{id:?}, which a reader isn't told of"),
        }
    }

    /// A node by its role and name; without a name, by the words drawn on it, or else its place.
    fn what(&self, n: &Node) -> String {
        if !name(n).is_empty() {
            return format!("{:?} {:?}", n.role(), name(n));
        }
        let on_it = self.words.iter().filter(|(_, at)| holds(n, *at));
        let words: Vec<_> = on_it.map(|(s, _)| s.as_str()).collect();
        if !words.is_empty() {
            return format!("{:?} showing {:?}", n.role(), words.join(" "));
        }
        let at = n.bounds().map(|b| (b.x0.round(), b.y0.round()));
        format!("{:?} at {:?}", n.role(), at.unwrap_or_default())
    }
}

fn words_in(shape: &Shape, clip: Rect, out: &mut Vec<(String, Pos2)>) {
    match shape {
        Shape::Vec(all) => all.iter().for_each(|s| words_in(s, clip, out)),
        Shape::Text(t) => {
            let at = t.galley.rect.translate(t.pos.to_vec2()).min + vec2(2.0, 5.0);
            if clip.contains(at) {
                out.push((t.galley.text().to_owned(), at));
            }
        }
        _ => {}
    }
}

/// What a reader calls it: its name, or a line of text's words.
fn name(n: &Node) -> &str {
    n.label().or(n.value()).unwrap_or_default()
}

/// Words as they are compared: without spaces, breaks and the dots of a cut.
fn plain(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    s.trim_end_matches(['…', '.', '·']).to_lowercase()
}

fn holds(n: &Node, p: Pos2) -> bool {
    n.bounds().is_some_and(|b| {
        let r = Rect::from_min_max(
            pos2(b.x0 as f32, b.y0 as f32),
            pos2(b.x1 as f32, b.y1 as f32),
        );
        r.expand(3.0).contains(p)
    })
}

/// Everything wrong with the tree as the window stands: the kind of fault, then what has it.
fn faults(w: &Window) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    // What is drawn is told where it is drawn.
    for (words, at) in &w.words {
        let wanted = plain(words);
        if !wanted.chars().any(char::is_alphanumeric) {
            continue;
        }
        let has = |s: Option<&str>| s.is_some_and(|s| plain(s).contains(&wanted));
        // Why a button is off is drawn beside it, line by line, and told on the button itself.
        let line = wanted.len() > 8;
        let said = w.nodes.values().any(|n| {
            let here = holds(n, *at);
            let why = (here || (line && n.is_disabled())) && has(n.description());
            why || (here && (has(n.label()) || has(n.value())))
        });
        if !said {
            out.push(("unsaid", words.clone()));
        }
    }
    for n in w.nodes.values() {
        let what = w.what(n);
        let row = matches!(n.role(), Role::TreeItem | Role::ListBoxOption);
        let control = matches!(
            n.role(),
            Role::Button | Role::CheckBox | Role::RadioButton | Role::Tab | Role::Link
        );
        // System Info's places for the mouse alone have a stop for the keys and the reader beside
        // them (facts/stops.rs), with the names.
        let clicked = n.supports_action(Action::Click) && w.app.section != Section::SysInfo;
        let used = n.supports_action(Action::Focus) || clicked || control || row;
        if used && !n.is_hidden() {
            let known = !matches!(n.role(), Role::Unknown | Role::GenericContainer);
            if !known || !name(n).chars().any(char::is_alphanumeric) {
                out.push(("no name", what.clone()));
            }
        }
        let state = match n.role() {
            Role::CheckBox | Role::RadioButton => n.toggled().is_some(),
            Role::Tab => n.is_selected().is_some(),
            _ if row => {
                let place = n.position_in_set().is_some() && n.size_of_set().is_some();
                // Windows tells a row's tick no other way than in its name (list/access.rs).
                let ticked = n.toggled().is_none() || name(n).ends_with("checked");
                n.is_selected().is_some() && place && ticked
            }
            _ => true,
        };
        if !state {
            out.push(("no state", what.clone()));
        }
        if control && n.is_disabled() && n.description().is_none() {
            out.push(("off without why", what));
        }
    }
    out
}

/// Tab goes round through every control, in the order of the window, and shows where it is.
fn faults_of_tab(w: &mut Window) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let part = |w: &Window, id: Id| {
        let bounds = w.nodes.get(&id.accesskit_id()).and_then(|n| n.bounds());
        bounds.map(|b| {
            let below = b.y0 as f32 >= m::CLIENT_H - m::BOTTOM_H;
            match b.x1 as f32 <= m::SIDEBAR_W {
                true => 0,
                false => 1 + i32::from(below),
            }
        })
    };
    let mut there = w.round(Modifiers::NONE);
    let first = there.iter().position(|id| part(w, *id) == Some(0));
    let first = first.expect("the sections are stops");
    there.rotate_left(first);
    // Rotated to the first of the sections, not to the one the round began in.
    while there.last().is_some_and(|id| part(w, *id) == Some(0)) {
        there.rotate_right(1);
    }
    let parts: Vec<_> = there.iter().map(|id| part(w, *id)).collect();
    if !parts.is_sorted() {
        let told: Vec<_> = there.iter().map(|id| w.told(*id)).collect();
        out.push(("order", format!("{told:#?}")));
    }
    // Every control that can be used is a stop.
    for (id, n) in &w.nodes {
        let control = matches!(
            n.role(),
            Role::Button | Role::CheckBox | Role::RadioButton | Role::Tab | Role::Link
        );
        // System Info's facts are one stop, and the arrows go through them.
        let inside = w.app.section == Section::SysInfo && part_of_view(w, *id);
        let stop = there.iter().any(|s| s.accesskit_id() == *id);
        if control && !n.is_disabled() && !stop && !inside {
            out.push(("not by Tab", w.what(n)));
        }
    }
    // Once more round, looking at each stop.
    for _ in 0..there.len() {
        w.press(Key::Tab, Modifiers::NONE);
        let Some(at) = w.focused() else {
            w.press(Key::Tab, Modifiers::NONE);
            continue;
        };
        let Some(node) = w.nodes.get(&at.accesskit_id()) else {
            out.push(("no name", w.told(at)));
            continue;
        };
        if !w.marks.iter().any(|r| holds(node, r.center())) {
            out.push(("no mark", w.told(at)));
        }
    }
    // And back.
    let mut back = w.round(Modifiers::SHIFT);
    back.reverse();
    let same = back.iter().position(|id| *id == there[0]);
    back.rotate_left(same.unwrap_or(0));
    if back != there {
        let told: Vec<_> = back.iter().map(|id| w.told(*id)).collect();
        out.push(("order", format!("Shift+Tab goes another way: {told:#?}")));
    }
    out
}

/// Whether `id` is somewhere inside a part of the page that is one stop itself.
fn part_of_view(w: &Window, id: NodeId) -> bool {
    let mut at = id;
    while let Some((up, n)) = w.nodes.iter().find(|(_, n)| n.children().contains(&at)) {
        if n.role() == Role::TabList {
            return false;
        }
        if n.supports_action(Action::Focus) {
            return true;
        }
        at = *up;
    }
    false
}

/// Fails for each fault in `found` (its page first) that [`KNOWN`] doesn't have, and for each line
/// of [`KNOWN`] about one of `pages` that no fault needs.
fn check(pages: &[String], found: Vec<(String, &'static str, String)>) {
    let same = |(page, kind, what): &(String, &'static str, String), k: &(&str, &str, &str)| {
        page == k.0 && *kind == k.1 && what == k.2
    };
    let mut wrong: Vec<String> = found
        .iter()
        .filter(|f| !KNOWN.iter().any(|k| same(f, k)))
        .map(|(page, kind, what)| format!("{page}: {kind}: {what}"))
        .collect();
    wrong.extend(
        KNOWN
            .iter()
            .filter(|(page, ..)| pages.iter().any(|p| p == page))
            .filter(|k| !found.iter().any(|f| same(f, k)))
            .map(|(page, kind, what)| {
                format!("{page}: {kind}: {what}: repaired, take its line out of KNOWN")
            }),
    );
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The faults of the window as it stands, then of a walk round with Tab, with the page's name.
fn all_faults(w: &mut Window, page: &str) -> Vec<(String, &'static str, String)> {
    let mut found = faults(w);
    found.extend(faults_of_tab(w));
    let with_page = |(kind, what)| (page.to_owned(), kind, what);
    found.into_iter().map(with_page).collect()
}

/// Every page of the window that shows made-up data.
fn every_page() -> Vec<(Section, Option<&'static str>)> {
    let mut all = Vec::new();
    for s in Section::ALL {
        if s.pages().is_empty() {
            all.push((s, None));
        }
        for p in s.pages() {
            if s != Section::SysInfo || ["summary", "cpu", "storage"].contains(&p.id) {
                all.push((s, Some(p.id)));
            }
        }
    }
    all
}

/// Lets a page's threads bring the made-up list; a page that never does fails.
fn settle(w: &mut Window) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let reading = |w: &Window| w.words.iter().any(|(s, _)| s.starts_with("Reading"));
    while reading(w) {
        let late = std::time::Instant::now() >= until;
        assert!(!late, "{} is still reading", w.app.section_id());
        std::thread::sleep(std::time::Duration::from_millis(20));
        w.frame(vec![]);
    }
    w.frame(vec![]);
}

#[test]
fn every_page_is_told_as_it_is_shown_and_can_be_used_by_keys_alone() {
    let (mut pages, mut found) = (Vec::new(), Vec::new());
    for (section, page) in every_page() {
        let mut w = Window::open(section, page);
        settle(&mut w);
        let headings = w.nodes.values().filter(|n| n.role() == Role::Heading);
        if section != Section::SysInfo {
            assert!(headings.count() <= 1, "one title a page");
        }
        let id = w.app.section_id();
        found.extend(all_faults(&mut w, &id));
        pages.push(id);
    }
    // A page that is gone leaves no line behind.
    let lines = KNOWN.iter().map(|k| k.0).filter(|p| *p != RESULTS);
    for page in lines {
        assert!(pages.iter().any(|p| p == page), "no page {page}");
    }
    check(&pages, found);
}

/// What [`KNOWN`] calls Custom Clean with Analyze's results.
const RESULTS: &str = "custom results";

/// Custom Clean once Analyze is through: its table of what was found.
#[test]
fn the_results_of_analyze_are_told_row_by_row() {
    let mut w = Window::open(Section::Custom, None);
    let finding = |label: &str, bytes| Finding {
        label: label.into(),
        files: 3,
        bytes,
        registry: 0,
        skipped: 0,
        not_yet: false,
        cut_short: false,
    };
    w.app.state.custom.run = Run::Done(Report {
        findings: vec![
            finding("Example - Cache", 4096),
            finding("Example - Logs", 10),
        ],
        stopped: None,
        elapsed: std::time::Duration::from_secs(1),
        left_out: Vec::new(),
    });
    w.frame(vec![]);
    w.frame(vec![]);
    let rows = w.nodes.values().filter(|n| name(n).contains("Example - "));
    assert_eq!(rows.count(), 2, "a row each");
    let found = all_faults(&mut w, RESULTS);
    check(&[RESULTS.to_owned()], found);
}

/// The crash report is a window of its own: said as one, with the keys inside until it closes, and
/// then back where they were.
#[test]
fn the_crash_report_keeps_the_keys_and_gives_them_back() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut w = Window::open(Section::Options, Some("settings"));
    let before = crate::pages::options::theme_id(theme::Choice::Light);
    w.ctx.memory_mut(|m| m.request_focus(before));
    w.frame(vec![]);
    w.app.crash_report = Some(crate::crashui::example(dir.path(), false));
    w.frame(vec![]);
    w.frame(vec![]);
    let dialog = |w: &Window| {
        let mut all = w.nodes.iter().filter(|(_, n)| n.role() == Role::Dialog);
        let (id, n) = all.next().expect("told as a dialog");
        (*id, n.clone())
    };
    let (id, n) = dialog(&w);
    assert!(n.is_modal() && !name(&n).is_empty() && n.description().is_some());
    let focused = w.focused().expect("the keys are somewhere");
    assert_eq!(focused.accesskit_id(), id, "they start on the window");
    let found = faults(&w);
    assert!(found.is_empty(), "{found:#?}");

    let stops = w.round(Modifiers::NONE);
    let mut names = Vec::new();
    for _ in &stops {
        w.press(Key::Tab, Modifiers::NONE);
        let at = w.focused().expect("inside");
        let node = &w.nodes[&at.accesskit_id()];
        names.push(name(node).to_owned());
        let marked = w.marks.iter().any(|r| holds(node, r.center()));
        let whole = at.accesskit_id() == id;
        assert!(marked || whole, "no mark on {}", w.told(at));
        let mut up = at.accesskit_id();
        while up != id {
            let parent = w.nodes.iter().find(|(_, n)| n.children().contains(&up));
            up = *parent
                .unwrap_or_else(|| panic!("outside: {}", w.told(at)))
                .0;
        }
    }
    for button in ["Close", "Copy report"] {
        assert!(names.iter().any(|n| n == button), "{button} in {names:?}");
    }
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.crash_report.is_none(), "Escape closes it");
    assert_eq!(w.focused(), Some(before), "the keys are back");
}

/// That a choice isn't kept is said when it becomes so, not only found by who looks for it.
#[test]
fn a_choice_that_is_not_saved_is_announced() {
    use crate::prefs::Kept;
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let page = Section::Options.pages()[0];
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(700.0, 600.0));
        pages::options::options_page(ui, r, page, theme::Choice::Light, Kept::No);
    });
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update.expect("a tree");
    let line = update.nodes.iter().map(|(_, n)| n);
    let mut line = line.filter(|n| name(n) == pages::options::NOT_KEPT);
    let line = line.next().expect("the line is told");
    assert_eq!(line.live(), Some(Live::Polite));
}
