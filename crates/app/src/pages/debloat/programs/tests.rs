use super::look::Read;
use super::*;
use crate::pages::debloat::State as Section;
use crate::pages::debloat::headless::Page;
use accesskit::Role;
use egui::Event;
use mcl_debloat::programs::{Program, Scope};

fn program(which: Which, name: &str) -> Program {
    Program {
        which,
        name: name.into(),
        scope: Scope::Pc,
        version: Some("1.2.3.4".into()),
        size: None,
        running: Some(which == Which::Edge),
        uninstaller: true,
        no_remove: false,
        icon: None,
    }
}

fn windows_11(region: u32) -> Programs {
    Programs {
        build: 26100,
        region: Some(region),
        programs: vec![
            program(Which::Edge, "Microsoft Edge"),
            program(Which::WebView2, "Microsoft Edge WebView2 Runtime"),
            program(Which::Teams, "Classic Teams"),
        ],
        edge_held: Some(false),
        ..Programs::default()
    }
}

fn of(facts: Programs) -> Read {
    Read {
        facts: Arc::new(facts),
        ..Read::default()
    }
}

/// The tab in front, with these facts; its measuring gives each program 5 MB.
fn page(read: fn() -> Read) -> Page {
    let source = read::Source {
        read,
        measure: |read| {
            let mut all = read.facts.as_ref().clone();
            all.programs.iter_mut().for_each(|p| p.size = Some(5 << 20));
            all
        },
    };
    let mut programs = State::from(Facts::from(source));
    programs.open = true;
    let st = Section {
        programs,
        ..Section::default()
    };
    let mut p = Page::of("apps", st, "Looking for these programs");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while p.shows("Measuring...") {
        assert!(std::time::Instant::now() < end, "never measured");
        std::thread::sleep(std::time::Duration::from_millis(5));
        p.frame(vec![]);
    }
    p.frame(vec![]);
    p
}

#[test]
fn each_program_has_a_row_also_one_that_isnt_there() {
    let p = page(|| of(windows_11(84)));
    assert!(p.shows("3 installed, 1 running now."), "{:?}", p.drawn);
    let edge = "Microsoft Edge, Running, for: The whole PC, version: 1.2.3.4, size: 5.0 MB";
    assert!(p.says(edge), "{:?}", p.said);
    assert!(p.says("Microsoft OneDrive, Not found"));
}

#[test]
fn a_removal_is_described_and_its_button_is_off() {
    let mut p = page(|| of(windows_11(84)));
    // The first row is selected: Edge, in France.
    assert!(p.shows("Can be removed with its own uninstaller"));
    assert!(p.shows("The way back: Install it again"));
    let button = |p: &Page| {
        let mut all = p.said.iter().filter(|(role, ..)| *role == Role::Button);
        all.find(|(_, name, _)| name == "Remove...").cloned()
    };
    let (.., on) = button(&p).expect("a button");
    assert!(!on, "it takes no click");
    assert!(p.shows("Removing isn't switched on yet"));
    // What stays has no button at all.
    p.click("Microsoft Edge WebView2 Runtime");
    assert!(p.shows("Can't be removed here"));
    assert!(p.shows("other programs draw their windows with it"));
    assert!(button(&p).is_none());
}

#[test]
fn edge_stays_outside_the_economic_area() {
    let p = page(|| of(windows_11(244)));
    assert!(p.shows("Can't be removed here"));
    assert!(p.shows("only in the European Economic Area"));
}

#[test]
fn what_couldnt_be_read_is_said() {
    let p = page(|| {
        of(Programs {
            unread: vec![Which::OneDrive],
            ..windows_11(84)
        })
    });
    assert!(p.shows("1 couldn't be looked for"));
    assert!(p.says("Microsoft OneDrive, Not known"));
}

#[test]
fn the_tabs_change_the_page_and_a_row_can_be_copied() {
    let mut p = page(|| of(windows_11(84)));
    p.click("Classic Teams");
    p.frame(vec![Event::Copy]);
    assert_eq!(p.copied.len(), 1);
    assert!(p.copied[0].contains("Classic Teams"), "{:?}", p.copied);
    p.click("Store apps");
    assert!(!p.st.programs.open && !p.shows("Classic Teams"));
    p.click("Edge, OneDrive and others");
    assert!(p.st.programs.open);
    let tabs = p.said.iter().filter(|(role, ..)| *role == Role::Tab);
    assert_eq!(tabs.count(), 2);
}

#[test]
fn what_runs_isnt_known_when_windows_doesnt_say() {
    let p = page(|| {
        let mut facts = windows_11(84);
        facts.programs.iter_mut().for_each(|p| p.running = None);
        of(facts)
    });
    assert!(p.shows("3 installed. Which of them run isn't known"));
    assert!(p.says("Microsoft Edge, Installed, may be running"));
    assert!(!p.shows("running now"), "{:?}", p.drawn);
}

/// Counting is said while it lasts, and that it failed only once it has ended without an answer.
#[test]
fn a_count_couldnt_be_made_only_once_it_has_ended() {
    use mcl_debloat::programs::OneDrive;
    let facts = Arc::new(Programs {
        programs: vec![program(Which::OneDrive, "Microsoft OneDrive")],
        onedrive: OneDrive {
            signed_in: Some(true),
            cloud: Cloud::Counting,
            ..OneDrive::default()
        },
        ..windows_11(84)
    });
    let mut st = State::from(Facts::default());
    let mut said = |measured| {
        st.look(&facts, measured);
        let row = st
            .view
            .rows
            .iter()
            .find(|r| r.item.which == Which::OneDrive);
        let lines = details(row.unwrap());
        lines.iter().any(|(l, _)| l.contains("couldn't be counted"))
    };
    assert!(!said(false));
    assert!(said(true));
}

/// Every line fits the smallest window, for the program with the most to say.
#[test]
fn the_longest_details_fit() {
    use mcl_debloat::programs::{OneDrive, Online};
    let mut p = page(|| {
        of(Programs {
            programs: vec![program(Which::OneDrive, "Microsoft OneDrive")],
            onedrive: OneDrive {
                signed_in: Some(true),
                cloud: Cloud::Counted(Online {
                    files: 120_000,
                    more: true,
                }),
                folders: vec!["Desktop", "Documents", "Pictures"],
            },
            ..windows_11(84)
        })
    });
    p.click("Microsoft OneDrive");
    assert!(p.shows("At least 120000 files"));
    assert!(p.shows("The way back:"), "{:?}", p.drawn);
    assert!(p.drawn.iter().all(|s| s.pos.y < 709.0));
}

#[test]
fn a_row_keeps_its_number_in_a_new_reading() {
    let mut st = State::from(Facts::default());
    st.look(&Arc::new(windows_11(84)), true);
    let id = |st: &State| {
        let row = st.view.rows.iter().find(|r| r.item.which == Which::Teams);
        row.unwrap().id
    };
    let before = id(&st);
    let mut less = windows_11(84);
    less.programs.remove(0);
    st.look(&Arc::new(less), true);
    assert_eq!(id(&st), before);
}
