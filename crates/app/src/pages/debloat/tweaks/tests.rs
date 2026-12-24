//! The page run headless, with the made-up tweaks and facts.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use egui::{Context, Event, Modifiers, RawInput};

use super::*;
use crate::nav::DEBLOAT;
use crate::text::Seen;

const NAMES: [&str; 7] = [
    "Turn off harbour reports",
    "Stop keeping the tide log",
    "Hide paper boat offers",
    "Turn off lighthouse tips",
    "Turn off the sail history",
    "Keep the compass on this PC",
    "Turn off the old anchor sound",
];

struct Shown {
    ctx: Context,
    st: State,
    drawn: Vec<Seen>,
    copied: Vec<String>,
    /// What a screen reader gets: each control's name, and whether it is off.
    said: Vec<(String, bool)>,
}

fn privacy() -> Page {
    *DEBLOAT.iter().find(|p| p.id == "privacy").unwrap()
}

impl Shown {
    fn of(read: Read) -> Shown {
        let ctx = Context::default();
        ctx.enable_accesskit();
        Shown {
            ctx,
            st: State::of(demo::made_up(), read),
            drawn: Vec::new(),
            copied: Vec::new(),
            said: Vec::new(),
        }
    }

    /// The page once its facts are read.
    fn ready() -> Shown {
        let mut p = Shown::of(demo::facts);
        p.until("read", |p| p.says("state: Off"));
        p
    }

    fn view(&mut self) -> &mut View {
        self.st.pages.get_mut("privacy").unwrap()
    }

    fn frame(&mut self, events: Vec<Event>) {
        // The page as the smallest window has it.
        let area = Rect::from_min_max(pos2(256.0, 60.0), pos2(1008.0, 627.0));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 669.0))),
            events,
            ..RawInput::default()
        };
        let st = &mut self.st;
        let mut out = self.ctx.run_ui(input, |ui| page(ui, area, privacy(), st));
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        self.copied = (out.platform_output.commands.iter())
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.said = (update.nodes.iter())
                .filter_map(|(_, n)| {
                    let name = n.label().or_else(|| n.value())?;
                    Some((name.to_owned(), n.is_disabled()))
                })
                .collect();
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Shown) -> bool) {
        // Only a hang reaches the end.
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.frame(vec![]);
            if done(self) {
                return;
            }
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shows(&self, words: &str) -> bool {
        self.drawn.iter().any(|s| s.text.contains(words))
    }

    fn says(&self, words: &str) -> bool {
        self.said.iter().any(|(s, _)| s.contains(words))
    }

    /// The tweaks in the list, from the top.
    fn listed(&mut self) -> Vec<String> {
        let v = self.view();
        let ids = v.ids.iter().filter(|id| **id >= FIRST_TWEAK);
        ids.map(|id| v.cell(*id, 0)).collect()
    }

    fn click(&mut self, at: egui::Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    fn filter(&mut self, f: Filter) {
        self.view().filter = f;
        self.frame(vec![]);
    }

    /// Chooses the tweak whose name starts so.
    fn choose(&mut self, name: &str) {
        self.filter(Filter::All);
        let v = self.view();
        let id = v.ids.iter().find(|id| v.cell(**id, 0).starts_with(name));
        let id = *id.unwrap_or_else(|| panic!("{name} isn't listed"));
        v.table.list.sel = Selection::one(id);
        self.frame(vec![]);
    }
}

#[test]
fn the_made_up_tweaks_are_right_and_show_each_state() {
    let tweaks = demo::made_up().tweaks;
    assert_eq!(tweaks.len(), NAMES.len());
    let facts = demo::facts(&tweaks);
    let states: Vec<_> = tweaks
        .iter()
        .map(|t| state_text(Some(&mcl_tweaks::state(t, &facts))))
        .collect();
    assert_eq!(
        states,
        [
            "Off",
            "Partly on",
            "On",
            "Changed elsewhere",
            "Set by a policy",
            "Couldn't be read",
            "Not for this PC"
        ]
    );
}

#[test]
fn the_page_lists_what_is_for_this_pc_by_group() {
    let mut p = Shown::ready();
    assert_eq!(p.listed(), NAMES[..6]);
    assert!(p.shows(
        "6 tweaks for this PC, 1 of them on, 1 couldn't be read. 1 more isn't for this PC."
    ));
    assert!(p.shows("Diagnostic data"));
    let row = "Turn off harbour reports, state: Off, level: Careful, takes effect: Restart";
    assert!(p.says(row), "{:?}", p.said);
    p.filter(Filter::On);
    assert_eq!(p.listed(), ["Hide paper boat offers"]);
    p.filter(Filter::All);
    assert_eq!(p.listed(), NAMES);
}

/// The filter's buttons take a click.
#[test]
fn a_click_on_a_filter_changes_the_list() {
    let mut p = Shown::ready();
    let ctx = p.ctx.clone();
    let mut third = 256.0 + 16.0 + 10.0;
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        third = 256.0 + 16.0 + 10.0;
        for f in &Filter::ALL[..2] {
            third += table::measure(ui, f.label()) + 24.0 + 6.0;
        }
    });
    out.textures_delta.clear();
    p.click(pos2(third, 60.0 + 70.0));
    assert_eq!(p.listed(), NAMES);
}

#[test]
fn the_search_finds_words_and_values() {
    let mut p = Shown::ready();
    for (words, found) in [
        ("telemetry", NAMES[0]),
        ("harboursvc", NAMES[0]),
        ("tide", NAMES[1]),
    ] {
        p.view().search = words.into();
        p.frame(vec![]);
        assert_eq!(p.listed(), [found], "{words}");
    }
    p.view().search = "submarine".into();
    p.frame(vec![]);
    assert!(p.shows("No tweak matches the search."));
    assert!(p.shows("Pick a tweak"));
}

/// The first tweak is chosen when the page opens, and everything about it stands below: each value,
/// service and task by name, now, on and off.
#[test]
fn what_exactly_changes_is_named() {
    let p = Shown::ready();
    for words in [
        "What you lose: The harbour can't suggest a quieter berth any more.",
        "Needs an administrator's rights. Takes effect after a restart.",
    ] {
        assert!(p.shows(words), "{words}: {:?}", p.drawn);
    }
    for row in [
        r"HKLM\SOFTWARE\Policies\Example\Harbour, AllowReports (a policy), now: not there, on: DWORD 0, off: not there",
        "Service HarbourSvc, now: Automatic (delayed start), on: Disabled, off: Automatic (delayed start)",
        r"Scheduled task \Example\Harbour\Daily report, now: enabled, on: disabled, off: enabled",
    ] {
        assert!(p.says(row), "{row}: {:?}", p.said);
    }
}

/// A warning is above the switch, in the smallest window too.
#[test]
fn a_warning_stands_before_the_switch() {
    let mut p = Shown::ready();
    p.choose("Keep the compass");
    // The lowest line that starts so: the reason beside the switch.
    let y = |p: &Shown, words: &str| {
        let seen = p.drawn.iter().filter(|s| s.text.starts_with(words));
        let lowest = seen.map(|s| s.pos.y).reduce(f32::max);
        lowest.unwrap_or_else(|| panic!("{words} isn't shown"))
    };
    let warning = y(&p, "Warning: On a boat");
    assert!(warning < y(&p, "It couldn't be read: access is denied."));
    assert!(p.shows("Expert: only if you know this setting."));
}

/// Each state that needs words has them, and says why the switch can't be used.
#[test]
fn each_state_says_why() {
    let mut p = Shown::ready();
    for (name, words) in [
        ("Stop keeping", "Some of what it changes is set"),
        (
            "Turn off lighthouse",
            "neither the tweak's nor Windows' own",
        ),
        ("Turn off the sail", "A policy decides"),
        ("Keep the compass", "It couldn't be read: access is denied."),
        ("Turn off the old anchor", "Up to Windows 8.1."),
        ("Hide paper boat", "this version only shows the state"),
    ] {
        p.choose(name);
        assert!(p.says(words), "{name}: {words}: {:?}", p.said);
    }
}

/// The act is off: its button takes no click, whatever the state.
#[test]
fn the_switch_is_off() {
    let mut p = Shown::ready();
    for name in NAMES {
        p.choose(name);
        let label = if name.starts_with("Hide paper") {
            "Turn off"
        } else {
            "Turn on"
        };
        let buttons: Vec<bool> = p
            .said
            .iter()
            .filter(|s| s.0 == label)
            .map(|s| s.1)
            .collect();
        assert_eq!(buttons, [true], "{name}: {:?}", p.said);
    }
}

#[test]
fn a_click_chooses_and_ctrl_c_copies_the_row() {
    let mut p = Shown::ready();
    let at = p.drawn.iter().find(|s| s.text == NAMES[1]).unwrap().pos;
    p.click(at + vec2(3.0, 5.0));
    assert!(p.shows("Windows no longer writes down each tide."));
    p.frame(vec![Event::Copy]);
    assert_eq!(p.copied.len(), 1, "{:?}", p.copied);
    assert!(p.copied[0].contains("Partly on"), "{:?}", p.copied);
}

/// While nothing is known, nothing is claimed; a reader that breaks is said too.
#[test]
fn what_isnt_known_is_never_shown_as_off() {
    static GO: AtomicU32 = AtomicU32::new(0);
    let mut p = Shown::of(|t| {
        while GO.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
        demo::facts(t)
    });
    p.frame(vec![]);
    p.frame(vec![]);
    assert_eq!(p.listed(), NAMES);
    assert!(p.says("state: Reading..."));
    assert!(!p.says("state: Off"));
    assert!(p.shows("Its state isn't known yet."));
    GO.store(1, Ordering::SeqCst);
    p.until("read", |p| p.says("state: Off"));

    let mut p = Shown::of(|_| panic!("on purpose"));
    p.until("failed", |p| p.shows("The states couldn't be read"));
    assert!(!p.says("state: Off"));
    // Nothing is read any more, and no tweak is said to be for another PC.
    assert!(p.says("state: Couldn't be read"));
    for words in ["Reading...", "Not for this PC", "isn't known yet"] {
        assert!(!p.shows(words) && !p.says(words), "{words}: {:?}", p.said);
    }
    assert!(p.shows("It couldn't be read: something went wrong"));
    assert_eq!(p.listed(), NAMES);
}

/// The facts are read once a visit, and again on the next.
#[test]
fn a_new_visit_reads_again() {
    static READS: AtomicU32 = AtomicU32::new(0);
    let mut p = Shown::of(|t| {
        READS.fetch_add(1, Ordering::SeqCst);
        demo::facts(t)
    });
    p.until("read", |p| p.says("state: Off"));
    p.frame(vec![]);
    assert_eq!(READS.load(Ordering::SeqCst), 1);
    // Two frames of another page.
    for _ in 0..2 {
        let mut out = p.ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
    }
    p.until("read again", |_| READS.load(Ordering::SeqCst) == 2);
}

/// Every page that can hold tweaks is a page of the section.
#[test]
fn the_pages_are_the_sections() {
    for page in PAGES {
        assert!(DEBLOAT.iter().any(|p| p.id == page.id), "{}", page.id);
    }
}
