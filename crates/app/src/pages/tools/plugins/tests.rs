//! The Browser Plugins page run headless with made-up browsers: its states, what a new reading
//! keeps, and what its button does (nothing is ever started here).

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, OutputCommand, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);

struct Drawn {
    texts: Vec<String>,
    copied: Vec<String>,
}

impl Drawn {
    fn has(&self, want: &str) -> bool {
        self.texts.iter().any(|t| t == want)
    }
}

fn frame_at(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<Event>) -> Drawn {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    // As if the page had been drawn in the frame before: nothing makes it read again.
    (st.seen, st.focused) = (Some(ctx.cumulative_frame_nr()), true);
    take_drawn();
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    let mut out = ctx.run_ui(input, |ui| plugins(ui, area, st));
    out.textures_delta.clear();
    let copied = out.platform_output.commands.iter().filter_map(|c| match c {
        OutputCommand::CopyText(t) => Some(t.clone()),
        _ => None,
    });
    Drawn {
        copied: copied.collect(),
        texts: take_drawn().into_iter().map(|s| s.text).collect(),
    }
}

fn frame(ctx: &Context, st: &mut State, events: Vec<Event>) -> Drawn {
    frame_at(ctx, st, SIZE, events)
}

fn shown(which: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.made_up(which);
    (ctx, st)
}

/// The browser called `name` in front.
fn bring(st: &mut State, name: &str) {
    let tab = st.shown.iter().find(|s| s.tab.name == name);
    st.front = tab.unwrap().tab.key.clone();
}

/// A click at `p`: what the frame of the release drew and copied.
fn click(ctx: &Context, st: &mut State, p: Pos2) -> Drawn {
    let button = |pressed| Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    frame(ctx, st, vec![]);
    frame(ctx, st, vec![Event::PointerMoved(p), button(true)]);
    frame(ctx, st, vec![button(false)])
}

#[test]
fn a_browsers_extensions_with_every_column() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, vec![]);
    for want in [
        "4 extensions in 2 profiles, 1 switched off. Account: someone",
        "Firefox",
        "Google Chrome",
        "Microsoft Edge",
        "Enabled",
        "Name",
        "Version",
        "Publisher",
        "Profile",
        "Added by",
        "File",
        "Tab Garden",
        "3.1.0",
        "Example Project",
        "work",
        "A policy",
        "You",
        "Yes",
        "No",
    ] {
        assert!(drawn.has(want), "{want} in {:?}", drawn.texts);
    }
    assert!(!drawn.has("Archive Helper"), "another browser's");
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("none", "No browser was found for this account."),
        ("empty", "This browser has no extensions."),
        ("reading", "Reading the browsers' extensions…"),
        (
            "failed",
            "The list couldn't be read. Press F5 to try again.",
        ),
        ("closed", "The browsers' folders couldn't be read."),
        (
            "closed",
            "Browser extensions. Account: someone. %LocalAppData% couldn't be read",
        ),
        ("explorer", "Internet Explorer"),
        ("explorer", "Example Toolbar"),
    ] {
        let (ctx, mut st) = shown(which);
        let drawn = frame(&ctx, &mut st, vec![]);
        assert!(drawn.has(want), "{which}: {want} in {:?}", drawn.texts);
    }
    let (_, st) = shown("unread");
    let s = st.summary();
    assert!(
        s.ends_with(". work: extensions.json couldn't be understood"),
        "{s}"
    );
    let (_, st) = shown("late");
    assert!(st.summary().contains("Not everything was read in time"));
}

/// What the page says about each family shows whole, also in the narrowest window.
#[test]
fn why_nothing_is_switched_here_shows_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        for (which, front, why) in [
            ("1", "Firefox", FIREFOX),
            ("1", "Google Chrome", CHROMIUM),
            ("explorer", "Internet Explorer", OFF),
        ] {
            let (ctx, mut st) = shown(which);
            bring(&mut st, front);
            let all = frame_at(&ctx, &mut st, size, vec![]).texts.join(" ");
            assert!(all.contains(why), "{front}: {all}");
        }
    }
}

#[test]
fn a_click_shows_another_browser() {
    let (ctx, mut st) = shown("1");
    // Firefox's tab is the first; the next starts where it ends.
    click(&ctx, &mut st, pos2(400.0, 120.0));
    assert_eq!(st.shown[st.at()].tab.name, "Google Chrome");
    let drawn = frame(&ctx, &mut st, vec![]);
    assert!(drawn.has("Archive Helper"), "{:?}", drawn.texts);
}

/// Two installations of one browser, even with one name: each tab shows its own.
#[test]
fn two_browsers_of_one_name_have_a_tab_each() {
    let (ctx, mut st) = shown("twice");
    let mut tabs: Vec<Tab> = st.shown.iter().map(|s| s.tab.clone()).collect();
    tabs[1].name = tabs[0].name.clone();
    tabs[1].rows[0].name = "Only here".into();
    st.news(found(tabs), Stands::Done);
    // Each "Firefox" tab is 87 px or so: the second one's middle.
    click(&ctx, &mut st, pos2(400.0, 120.0));
    assert_eq!(st.at(), 1);
    let drawn = frame(&ctx, &mut st, vec![]);
    assert!(drawn.has("Only here"), "{:?}", drawn.texts);
}

/// A program that was never looked for isn't said to be missing.
#[test]
fn a_program_that_isnt_known_is_not_said_to_be_missing() {
    let (ctx, mut st) = shown("twice");
    bring(&mut st, "Firefox (Store app)");
    let all = frame(&ctx, &mut st, vec![]).texts.join(" ");
    assert!(all.contains("doesn't know this browser's program"), "{all}");
    assert!(!all.contains("wasn't found"), "{all}");
    bring(&mut st, "Firefox");
    let front = st.at();
    st.shown[front].tab.program = None;
    let all = frame(&ctx, &mut st, vec![]).texts.join(" ");
    assert!(all.contains("program wasn't found"), "{all}");
}

#[test]
fn tabs_that_dont_fit_go_on_another_line() {
    let (at, lines) = places(&[100.0, 100.0, 100.0], 250.0);
    assert_eq!(lines, 2);
    assert_eq!(at[2].min, pos2(0.0, TAB_H));
    assert_eq!(places(&[], 250.0).1, 1);
    // One wider than all: cut, on one line.
    assert_eq!(places(&[900.0], 250.0).0[0].width(), 250.0);
    let (ctx, mut st) = shown("many");
    let drawn = frame(&ctx, &mut st, vec![]);
    for s in &st.shown {
        assert!(drawn.has(&s.tab.name), "{}", s.tab.name);
    }
}

fn found(tabs: Vec<Tab>) -> Vec<News<Found, ()>> {
    vec![News::Rows(Found {
        listed: Listed {
            tabs,
            unread: vec![],
        },
        account: None,
    })]
}

/// A later reading replaces the list only once it has ended well; an extension keeps its number.
#[test]
fn a_new_reading_takes_over_when_it_has_ended() {
    let all = demo::tabs("1");
    let mut st = State::default();
    st.news(found(all[..1].to_vec()), Stands::Reading);
    assert_eq!(st.shown.len(), 1, "the first reading shows as it comes");
    st.news(found(all.clone()), Stands::Done);
    let ids = st.shown[0].ids.clone();
    let mut fewer = all.clone();
    fewer[0].rows.remove(0);
    st.news(found(fewer.clone()), Stands::Reading);
    assert_eq!(st.shown[0].ids, ids, "still the list before");
    st.news(vec![], Stands::Late);
    assert_eq!(st.shown[0].ids, ids, "never a half list in its place");
    st.news(found(fewer), Stands::Done);
    assert_eq!(st.shown[0].ids, ids[1..]);
    // The browser in front is gone: the first one shows.
    bring(&mut st, "Microsoft Edge");
    st.news(found(all[..2].to_vec()), Stands::Done);
    assert_eq!(st.at(), 0);
}

/// Two records of one extension: one row.
#[test]
fn an_extension_named_twice_is_listed_once() {
    let mut all = demo::tabs("1");
    let twice = all[0].rows[0].clone();
    all[0].rows.push(twice);
    let mut st = State::default();
    st.news(found(all), Stands::Done);
    assert_eq!(st.shown[0].ids.len(), 4);
    assert!(st.summary().starts_with("4 extensions"));
}

#[test]
fn a_screen_reader_hears_the_name_first_then_the_rest() {
    let (_, st) = shown("1");
    let s = &st.shown[0];
    assert_eq!(
        s.name(s.ids[2]),
        "Video Speed, off, Added in the browser, or by its sync, version 2.0, Someone, profile \
         default-release, C:\\Users\\someone\\Firefox\\default-release\\made-up-2"
    );
    assert_eq!(
        s.note(s.ids[2]).unwrap(),
        "Added in the browser, or by its sync. Off: switched off in the browser"
    );
}

/// The button starts the browser once for a click, and only for one: Firefox with its page,
/// another one plainly, its page's address copied.
#[test]
fn the_button_opens_the_browser_only_on_a_click() {
    static STARTS: AtomicUsize = AtomicUsize::new(0);
    fn made_up(program: &Path, argument: &str) -> std::io::Result<()> {
        assert_eq!(program, Path::new(r"C:\Made up\browser.exe"));
        let firefox = STARTS.fetch_add(1, Ordering::SeqCst) == 0;
        assert_eq!(argument, if firefox { "about:addons" } else { "" });
        Ok(())
    }
    let ended = |st: &mut State| {
        while st.starting.is_some() {
            st.started();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let said = st.said.clone().unwrap();
        assert_eq!(said.0, st.shown[st.at()].tab.key);
        said.1
    };
    let at = pos2(938.0, 119.0);
    let (ctx, mut st) = shown("1");
    st.start = Some(made_up);
    for _ in 0..3 {
        frame(&ctx, &mut st, vec![Event::PointerMoved(at)]);
    }
    assert_eq!(STARTS.load(Ordering::SeqCst), 0);
    let out = click(&ctx, &mut st, at);
    assert!(out.copied.is_empty(), "{:?}", out.copied);
    assert_eq!(ended(&mut st), Said::Started);
    bring(&mut st, "Google Chrome");
    let out = click(&ctx, &mut st, at);
    assert_eq!(out.copied, ["chrome://extensions"]);
    assert_eq!(ended(&mut st), Said::Started);
    assert_eq!(STARTS.load(Ordering::SeqCst), 2);
}

/// Internet Explorer's buttons, Save, and the button of a browser whose program wasn't found: a
/// click changes, copies and starts nothing.
#[test]
fn a_button_that_is_off_does_nothing() {
    fn never(_: &Path, _: &str) -> std::io::Result<()> {
        panic!("nothing is started")
    }
    let (ctx, mut st) = shown("explorer");
    st.start = Some(never);
    for y in [119.0, 157.0, 195.0, 600.0] {
        assert!(click(&ctx, &mut st, pos2(938.0, y)).copied.is_empty());
    }
    bring(&mut st, "Firefox");
    let front = st.at();
    st.shown[front].tab.program = None;
    assert!(click(&ctx, &mut st, pos2(938.0, 119.0)).copied.is_empty());
    assert!(st.starting.is_none() && st.said.is_none());
}
