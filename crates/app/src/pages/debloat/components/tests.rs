use super::*;
use crate::nav::DEBLOAT;
use crate::text::{self, Seen};
use egui::{Context, Event, Modifiers, RawInput};
use mcl_debloat::components::{Feature, Found, Package};
use std::time::{Duration, Instant};

fn feature(name: &str, caption: &str, state: i64) -> Feature {
    Feature {
        name: name.into(),
        caption: Some(caption.into()),
        state: Some(state),
    }
}

fn package(name: &str, state: u32) -> Package {
    Package {
        name: format!("{name}~31bf3856ad364e35~amd64~~10.0.1.1"),
        state: Some(state),
    }
}

fn made_up() -> Found {
    Found {
        build: 26100,
        edition: None,
        restart: false,
        features: Ok(vec![
            feature("TelnetClient", "Telnet Client", 2),
            feature("TFTP", "TFTP Client", 1),
            feature("DirectPlay", "DirectPlay", 3),
            feature("Printing-XPSServices-Features", "XPS Writer", 4),
        ]),
        packages: Ok(vec![package("OpenSSH-Client-Package", 0x70)]),
    }
}

/// The page run headless.
struct Page {
    ctx: Context,
    st: super::super::State,
    drawn: Vec<Seen>,
    copied: Vec<String>,
    /// The names of the rows and controls, and the roles, as screen readers get them.
    said: Vec<String>,
    roles: Vec<egui::accesskit::Role>,
}

impl Page {
    fn of(source: read::Source) -> Page {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let st = super::super::State {
            components: State::from(Facts::from(source)),
            ..Default::default()
        };
        let mut page = Page {
            ctx,
            st,
            drawn: Vec::new(),
            copied: Vec::new(),
            said: Vec::new(),
            roles: Vec::new(),
        };
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            page.frame(vec![]);
            if !page.shows("Reading Windows' components") {
                break;
            }
            assert!(Instant::now() < end, "never read");
            std::thread::sleep(Duration::from_millis(5));
        }
        page.frame(vec![]);
        page
    }

    fn frame(&mut self, events: Vec<Event>) {
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 1609.0));
        let input = RawInput {
            // Tall enough for every row.
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 1651.0))),
            events,
            ..RawInput::default()
        };
        let at = DEBLOAT.iter().position(|p| p.id == "components").unwrap();
        let st = &mut self.st;
        let mut out = self.ctx.run_ui(input, |ui| {
            super::super::debloat(ui, area, at, st);
        });
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        self.copied = (out.platform_output.commands.iter())
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        if let Some(update) = out.platform_output.accesskit_update.take() {
            let nodes = update.nodes.iter().map(|(_, n)| n);
            self.said = (nodes.clone())
                .filter_map(|n| n.label().or_else(|| n.value()).map(str::to_owned))
                .collect();
            self.roles = nodes.map(|n| n.role()).collect();
        }
    }

    fn shows(&self, words: &str) -> bool {
        self.drawn.iter().any(|s| s.text.contains(words))
    }

    fn click(&mut self, words: &str) {
        let seen = self.drawn.iter().find(|s| s.text == words);
        let at = seen.unwrap_or_else(|| panic!("{words} isn't shown")).pos + vec2(3.0, 5.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    /// These names in the order they stand in the Name column (Windows' own name for one may be
    /// the same words).
    fn places(&self, of: &[&str]) -> Vec<String> {
        let next = self.drawn.iter().find(|s| s.text == "State");
        let end = next.expect("the next column's title").pos.x;
        let mut found: Vec<&Seen> = (self.drawn.iter())
            .filter(|s| s.pos.x < end && of.contains(&s.text.as_str()))
            .collect();
        found.sort_by(|a, b| a.pos.y.total_cmp(&b.pos.y));
        found.iter().map(|s| s.text.clone()).collect()
    }
}

#[test]
fn each_component_is_under_its_group_with_its_state() {
    let p = Page::of(made_up);
    for words in [
        // The capabilities Windows doesn't name count too, and "PC" keeps its letters.
        "Printing and scanning: 5 not added, 1 not known",
        "Old components: 1 removed from this PC, ",
        "Telnet Client",
        "Removed from this PC",
        "Not known",
        "OpenSSH Client",
        "OpenSSH.Client",
        "This page only shows Windows' components",
        "language parts",
        "network drivers",
        "only administrators",
    ] {
        assert!(p.shows(words), "{words}: {:?}", p.drawn);
    }
    let row = "Telnet Client, state: Off, kind: Feature, Windows' name: TelnetClient. ";
    assert!(p.said.iter().any(|s| s.starts_with(row)), "{:?}", p.said);
}

#[cfg(windows)]
#[test]
fn the_reader_gives_up_before_the_page_does() {
    let reader = crate::win32::components::FEATURES_LIMIT;
    assert_eq!(reader.max(read::LIMIT), read::LIMIT);
}

/// What the page can do to Windows: nothing. No button, no tick box, no switch.
#[test]
fn the_page_offers_nothing_that_changes_windows() {
    use egui::accesskit::Role;
    let p = Page::of(made_up);
    assert!(
        p.roles
            .iter()
            .all(|r| *r != Role::CheckBox && *r != Role::Switch)
    );
    for word in ["Turn on", "Turn off", "Remove", "Install", "Apply"] {
        let offered = |s: &&String| s.as_str() == word;
        assert!(p.said.iter().find(offered).is_none(), "{word}");
    }
}

#[test]
fn what_couldnt_be_read_is_said_and_is_never_off() {
    let p = Page::of(|| Found {
        packages: Err(Why::Denied),
        ..made_up()
    });
    assert!(p.shows("The capabilities' states couldn't be read: Windows refused."));
    assert!(p.shows("Telnet Client"));
    let ssh = p.said.iter().find(|s| s.starts_with("OpenSSH Client,"));
    assert!(ssh.unwrap().contains("state: Not known"), "{ssh:?}");
    let p = Page::of(|| Found {
        features: Err(Why::TimedOut),
        ..made_up()
    });
    assert!(p.shows("Windows' features couldn't be read: Windows didn't answer in time."));
    assert!(p.shows("OpenSSH Client"));
}

#[test]
fn windows_7_lists_features_and_says_when_capabilities_came() {
    let p = Page::of(|| Found {
        build: 7601,
        edition: None,
        restart: false,
        packages: Err(Why::Missing),
        ..made_up()
    });
    assert!(p.shows("Capabilities came with Windows 10"));
    assert!(!p.shows("OpenSSH") && !p.shows("couldn't be read"));
    let p = Page::of(|| Found {
        build: 7601,
        edition: None,
        restart: false,
        features: Err(Why::Failed),
        packages: Err(Why::Missing),
    });
    let why = "Windows' features couldn't be read: Windows gave an error, which is in";
    assert!(p.shows(why), "{:?}", p.drawn);
    assert!(!p.shows(HINT) && !p.shows(" on."));
}

/// An empty answer and an unknown version are failures too, not a Windows without components.
#[test]
fn an_empty_answer_and_an_unknown_version_are_said() {
    let p = Page::of(|| Found {
        features: Ok(vec![]),
        ..made_up()
    });
    assert!(p.shows("Windows' features couldn't be read: Windows gave an empty list."));
    assert!(p.shows("OpenSSH Client"));
    let p = Page::of(|| Found {
        build: 0,
        edition: None,
        restart: false,
        packages: Err(Why::Missing),
        ..made_up()
    });
    let why = "The capabilities' states couldn't be read: Windows' version isn't known.";
    assert!(p.shows(why), "{:?}", p.drawn);
    assert!(p.shows("Telnet Client") && !p.shows("Capabilities came with Windows 10"));
}

#[test]
fn a_restart_windows_waits_for_is_said() {
    let waits = "Windows waits for a restart";
    assert!(!Page::of(made_up).shows(waits));
    let p = Page::of(|| Found {
        restart: true,
        ..made_up()
    });
    assert!(p.shows(waits), "{:?}", p.drawn);
}

#[test]
fn a_sort_by_state_stays_in_the_groups_and_a_row_can_be_copied() {
    let mut p = Page::of(made_up);
    let names = ["TFTP Client", "Telnet Client", "DirectPlay"];
    assert_eq!(
        p.places(&names),
        ["Telnet Client", "TFTP Client", "DirectPlay"]
    );
    p.click("State");
    p.frame(vec![]);
    assert_eq!(
        p.places(&names),
        ["TFTP Client", "Telnet Client", "DirectPlay"]
    );
    p.click("DirectPlay");
    p.frame(vec![Event::Copy]);
    assert_eq!(p.copied.len(), 1);
    assert!(p.copied[0].contains("DirectPlay") && p.copied[0].contains("Removed"));
}

#[test]
fn the_search_narrows_the_rows_not_the_totals() {
    let mut p = Page::of(made_up);
    let before = p.drawn.iter().find(|s| s.text.contains("1 off")).cloned();
    p.st.components.search = "ssh".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(p.shows("OpenSSH Client") && !p.shows("Telnet Client"));
    let total = before.expect("a total").text;
    assert!(p.shows(&total), "{total}");
    p.st.components.search = "nothing like it".into();
    p.frame(vec![]);
    assert!(p.shows("No component matches the search."));
}

/// A row has an icon to show: its program's, a stock one or our drawing.
#[test]
fn every_row_has_an_icon_source() {
    let mut st = State::from(Facts::from(made_up));
    st.look(&Arc::new(Components::new(made_up())));
    for row in &st.view.rows {
        let icon = &row.icon;
        let own = icon.exe.is_some() || icon.stock.is_some() || icon.kind == Kind::Component;
        assert!(own, "{}", row.item.id);
        if row.item.group == Group::Print {
            assert_eq!(icon.stock, Some(Stock::Printer));
        }
    }
}
