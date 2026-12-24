//! The bar without a window: frames of egui with made-up mouse, keys and screen reader requests,
//! and a made-up update check. Nothing here reaches the network but this computer's loopback.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::Sender;

use egui::accesskit::{self, Action, Role};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2, vec2};

use super::*;
use crate::theme::{DARK, LIGHT};

const VERSION: &str = "v9.8.7 (64-bit)";

/// The bar in a window of the default size, with a check that only counts.
struct Bar {
    ctx: egui::Context,
    check: UpdateCheck,
    /// The answering end of each check asked for, in order.
    asked: Rc<RefCell<Vec<Sender<Outcome>>>>,
    theme: &'static Theme,
    /// What the last frame drew, and said to the system.
    drawn: Vec<text::Seen>,
    out: egui::PlatformOutput,
    shapes: Vec<egui::Shape>,
}

impl Bar {
    fn new() -> Bar {
        let asked: Rc<RefCell<Vec<Sender<Outcome>>>> = Rc::default();
        let log = asked.clone();
        let mut bar = Bar {
            ctx: egui::Context::default(),
            check: UpdateCheck::with(Box::new(move |_| {
                let (answer, answered) = channel();
                log.borrow_mut().push(answer);
                answered
            })),
            asked,
            theme: &LIGHT,
            drawn: Vec::new(),
            out: Default::default(),
            shapes: Vec::new(),
        };
        bar.ctx.enable_accesskit();
        bar.frame(vec![]);
        bar
    }

    fn frame(&mut self, events: Vec<Event>) {
        let size = vec2(m::CLIENT_W, m::CLIENT_H);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let r = Rect::from_min_max(pos2(m::SIDEBAR_W, size.y - m::BOTTOM_H), size.to_pos2());
        let mut out = self.ctx.run_ui(input, |ui| {
            show(ui, r, self.theme, VERSION, &mut self.check)
        });
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        self.out = out.platform_output;
        self.shapes = out.shapes.into_iter().map(|s| s.shape).collect();
    }

    /// The drawn text that starts with `s`.
    fn seen(&self, s: &str) -> &text::Seen {
        self.drawn
            .iter()
            .find(|d| d.text.starts_with(s))
            .unwrap_or_else(|| panic!("no {s:?} in {:?}", self.drawn))
    }

    /// Where the last frame drew a focus mark: a dotted rectangle in the link's colour.
    fn mark(&self) -> Option<Rect> {
        let dotted = |mesh: &egui::Mesh| {
            mesh.vertices.len() > 8 && mesh.vertices.iter().all(|v| v.color == self.theme.link)
        };
        let mut marks = self.shapes.iter().filter_map(|s| match s {
            egui::Shape::Mesh(mesh) if dotted(mesh) => Some(mesh.calc_bounds()),
            _ => None,
        });
        let mark = marks.next();
        assert_eq!(marks.next(), None, "one mark at most");
        mark
    }

    /// A point on the drawn text that starts with `s`.
    fn on(&self, s: &str) -> Pos2 {
        self.seen(s).pos + vec2(8.0, 6.0)
    }

    fn button(&mut self, p: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(p),
            Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, true);
        self.button(p, false);
    }

    /// Presses `key` and leaves it down: again when it was let go first, or as Windows repeats a
    /// key held down (egui tells the two apart by the release).
    fn key(&mut self, key: Key, repeat: bool) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        if !repeat {
            self.frame(vec![event(false)]);
        }
        self.frame(vec![event(true)]);
    }

    /// The checks asked for and not answered yet.
    fn asked(&self) -> usize {
        self.asked.borrow().len()
    }

    /// The last check asked for ends with `outcome`; the bar's next frame.
    fn answer(&mut self, outcome: Outcome) {
        let answer = self.asked.borrow_mut().pop().expect("a check was asked");
        answer.send(outcome).expect("the bar waits for it");
        self.frame(vec![]);
    }

    fn nodes(&self) -> Vec<(accesskit::NodeId, accesskit::Node)> {
        let update = self.out.accesskit_update.as_ref();
        update.map(|u| u.nodes.clone()).unwrap_or_default()
    }

    /// The screen readers' node of the link.
    fn link(&self) -> (accesskit::NodeId, accesskit::Node) {
        let mut links = self
            .nodes()
            .into_iter()
            .filter(|(_, n)| n.role() == Role::Link);
        let link = links.next().expect("a link for screen readers");
        assert!(links.next().is_none(), "one link");
        link
    }
}

fn newer(version: &str) -> Outcome {
    Outcome::Newer(Box::new(Release {
        version: version.to_owned(),
        ..example()
    }))
}

/// A newer version the person's own check found opens its window; one found without being asked is
/// only said, and its line opens the window when it is clicked.
#[test]
fn a_newer_version_opens_its_window_when_the_person_asked() {
    let mut bar = Bar::new();
    bar.click(bar.on(LINK_TEXT));
    bar.answer(newer("10.0.0"));
    assert_eq!(bar.check.to_open().unwrap().version, "10.0.0");
    assert_eq!(bar.check.to_open(), None, "once");
    bar.click(bar.on("Version 10.0.0"));
    assert_eq!(bar.check.to_open().unwrap().version, "10.0.0");
    assert_eq!(bar.asked(), 0, "its line asks for no check");

    let mut bar = Bar::new();
    bar.check.may_look = true;
    bar.check.by_itself(&bar.ctx.clone(), true);
    assert_eq!(bar.asked(), 1);
    bar.answer(newer("10.0.0"));
    bar.seen("Version 10.0.0 is available");
    assert_eq!(bar.check.to_open(), None, "nobody asked");
    bar.click(bar.on("Version 10.0.0"));
    assert!(bar.check.to_open().is_some());
}

/// Switched off, no build looks by itself, wherever it would; the app's own check follows that.
#[test]
fn nothing_looks_by_itself_until_it_is_switched_on() {
    let here = || "http://127.0.0.1:8123".to_owned();
    let local = Sources {
        feed: here(),
        web: here(),
        raw: here(),
    };
    for test_build in [true, false] {
        assert!(!may_look(false, test_build, &local));
        assert!(!may_look(false, test_build, &Sources::github()));
        assert!(may_look(true, test_build, &local));
    }
    assert!(may_look(true, false, &Sources::github()));
    assert!(!may_look(true, true, &Sources::github()));
    if !crate::abilities::LOOK_FOR_UPDATES {
        assert!(!UpdateCheck::default().may_look);
    }
}

/// Without being asked it looks once as the app starts, says nothing while it does and nothing when
/// there is no news, and never looks when the person switched it off or in a build that may not.
#[test]
fn looking_by_itself_is_quiet_once_a_day_and_can_be_switched_off() {
    let mut bar = Bar::new();
    let ctx = bar.ctx.clone();
    bar.check.by_itself(&ctx, true);
    assert_eq!(bar.asked(), 0, "a build that may not");
    bar.check.may_look = true;
    bar.check.by_itself(&ctx, false);
    assert_eq!(bar.asked(), 0, "switched off");
    bar.check.by_itself(&ctx, true);
    bar.check.by_itself(&ctx, true);
    assert_eq!(bar.asked(), 1);
    bar.frame(vec![]);
    assert_eq!(bar.drawn.len(), 2, "quiet: {:?}", bar.drawn);
    assert!(!bar.link().1.is_busy());
    for quiet in [Outcome::Failed, Outcome::NoNewer] {
        bar.check.looked = None;
        bar.check.by_itself(&ctx, true);
        bar.answer(quiet);
        assert_eq!(bar.drawn.len(), 2, "quiet: {:?}", bar.drawn);
    }
    bar.check.by_itself(&ctx, true);
    assert_eq!(bar.asked(), 0, "it has looked today");

    // The person asks while it looks: it is their check now, not a second one.
    bar.check.looked = None;
    bar.check.by_itself(&ctx, true);
    bar.click(bar.on(LINK_TEXT));
    assert_eq!(bar.asked(), 1);
    bar.seen("Checking for updates");
    bar.answer(Outcome::Failed);
    bar.seen("Couldn't check for updates");
}

#[test]
fn a_click_on_the_link_asks_for_one_check() {
    let mut bar = Bar::new();
    bar.click(bar.on(LINK_TEXT));
    bar.frame(vec![]);
    assert_eq!(bar.asked(), 1);
}

#[test]
fn a_click_on_the_version_or_beside_the_link_asks_for_none() {
    let mut bar = Bar::new();
    let link = bar.seen(LINK_TEXT).pos;
    let end = m::CLIENT_W - m::LINK_RIGHT_MARGIN;
    for p in [
        bar.on(VERSION),
        // The space before the link, the end of the version's text.
        link + vec2(-3.0, 6.0),
        pos2(end + 6.0, link.y + 6.0),
        link + vec2(8.0, -8.0),
        link + vec2(8.0, 22.0),
    ] {
        bar.click(p);
        assert_eq!(bar.asked(), 0, "a click at {p:?}");
        assert_eq!(bar.out.cursor_icon, egui::CursorIcon::Default, "at {p:?}");
        assert_eq!(bar.seen(LINK_TEXT).fg, LIGHT.link, "at {p:?}");
    }
}

#[test]
fn enter_and_space_ask_only_with_the_focus() {
    for key in [Key::Enter, Key::Space] {
        let mut bar = Bar::new();
        bar.key(key, false);
        assert_eq!(bar.asked(), 0, "{key:?} without the focus");
        bar.key(Key::Tab, false);
        bar.frame(vec![]);
        bar.key(key, false);
        assert_eq!(bar.asked(), 1, "{key:?} with the focus");
        // The key held down goes on repeating after the answer: no check after check.
        bar.answer(Outcome::NoNewer);
        bar.key(key, true);
        assert_eq!(bar.asked(), 0, "{key:?} held");
        bar.key(key, false);
        assert_eq!(bar.asked(), 1, "{key:?} pressed again");
    }
}

#[test]
fn a_second_click_while_a_check_runs_asks_for_no_other() {
    let mut bar = Bar::new();
    let link = bar.on(LINK_TEXT);
    bar.click(link);
    bar.click(link);
    bar.key(Key::Tab, false);
    bar.frame(vec![]);
    bar.key(Key::Enter, false);
    assert_eq!(bar.asked(), 1, "while it runs");
    bar.answer(Outcome::Failed);
    bar.click(link);
    assert_eq!(bar.asked(), 1, "after its answer");
}

#[test]
fn the_bar_says_how_the_check_goes_and_only_what_it_answered() {
    let mut bar = Bar::new();
    assert_eq!(bar.drawn.len(), 2, "at rest: {:?}", bar.drawn);
    let rest = bar.seen(LINK_TEXT).pos;
    for (outcome, says) in [
        (Outcome::NoNewer, "No newer version found"),
        (newer("10.0.0"), "Version 10.0.0 is available"),
        (Outcome::Failed, "Couldn't check for updates"),
    ] {
        bar.click(bar.on(LINK_TEXT));
        // The frame of the click itself already says it: a click never looks dead.
        let note = bar.seen("Checking for updates").clone();
        assert!(note.pos.x < bar.seen(VERSION).pos.x, "left of the version");
        assert_eq!((note.style, note.fg), (UI, LIGHT.bar_note));
        assert_eq!(bar.drawn.len(), 3, "{:?}", bar.drawn);
        let link = matches!(outcome, Outcome::Newer(_));
        bar.answer(outcome);
        assert!(bar.seen(says).pos.x < bar.seen(VERSION).pos.x);
        // A newer version's line is a link, and the dot after it isn't part of that.
        assert_eq!(bar.drawn.len(), 3 + usize::from(link), "{:?}", bar.drawn);
        assert_eq!(bar.seen(says).style, if link { LINK } else { UI });
        assert_eq!(bar.seen(LINK_TEXT).pos, rest, "the link stays in place");
    }
}

#[test]
fn a_check_that_ends_without_an_answer_failed() {
    let mut bar = Bar::new();
    bar.click(bar.on(LINK_TEXT));
    bar.asked.borrow_mut().clear();
    bar.frame(vec![]);
    bar.seen("Couldn't check for updates");
}

#[test]
fn each_state_has_its_look_and_the_hand_shows_over_the_link_only() {
    for t in [&LIGHT, &DARK] {
        let mut bar = Bar::new();
        bar.theme = t;
        bar.frame(vec![]);
        let link = bar.on(LINK_TEXT);
        assert_eq!(bar.seen(LINK_TEXT).fg, t.link, "at rest");
        // Two frames: egui knows what is under the pointer from the frame before.
        bar.frame(vec![Event::PointerMoved(link)]);
        bar.frame(vec![]);
        assert_eq!(bar.seen(LINK_TEXT).fg, t.link_hover, "hovered");
        assert_eq!(bar.out.cursor_icon, egui::CursorIcon::PointingHand);
        bar.button(link, true);
        bar.frame(vec![]);
        assert_eq!(bar.seen(LINK_TEXT).fg, t.link_press, "held");
        bar.button(link, false);
        bar.frame(vec![]);
        assert_eq!(bar.seen(LINK_TEXT).fg, t.link_busy, "checking");
        assert_eq!(bar.out.cursor_icon, egui::CursorIcon::Default, "checking");
        bar.answer(Outcome::NoNewer);
        bar.frame(vec![Event::PointerMoved(bar.on(VERSION))]);
        bar.frame(vec![]);
        assert_eq!(bar.seen(LINK_TEXT).fg, t.link, "left");
        assert_eq!(bar.out.cursor_icon, egui::CursorIcon::Default, "left");
    }
}

#[test]
fn a_screen_reader_finds_a_link_named_check_for_updates() {
    let mut bar = Bar::new();
    let (id, node) = bar.link();
    assert_eq!(node.label(), Some("Check for updates"));
    assert!(node.supports_action(Action::Click));
    assert!(node.supports_action(Action::Focus));
    assert!(!node.is_busy());
    // Its own request to click starts the check too.
    bar.frame(vec![Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            action: Action::Click,
            target_tree: accesskit::TreeId::ROOT,
            target_node: id,
            data: None,
        },
    )]);
    assert_eq!(bar.asked(), 1);
    assert!(bar.link().1.is_busy(), "while it runs");
    let told = |bar: &Bar, says: &str| {
        let nodes = bar.nodes();
        let note = nodes
            .iter()
            .find(|(_, n)| n.value().or(n.label()).is_some_and(|l| l == says))
            .unwrap_or_else(|| panic!("no {says:?} for screen readers"));
        assert_eq!(note.1.live(), Some(accesskit::Live::Polite), "{says}");
    };
    told(&bar, "Checking for updates...");
    bar.answer(Outcome::NoNewer);
    told(&bar, "No newer version found");
    assert!(!bar.link().1.is_busy());
}

/// The real check, off this thread, against a made-up release on this computer's loopback.
fn checked(feed: String) -> Outcome {
    let closed = "http://127.0.0.1:9".to_owned();
    let sources = mcl_update::Sources {
        feed,
        web: closed.clone(),
        raw: closed,
    };
    let answered = start(&egui::Context::default(), sources);
    answered
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("an outcome")
}

/// A server that answers one request with `status` and `body`; its address.
fn serve(status: &'static str, body: &'static str) -> String {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}/latest", server.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        let mut got = Vec::new();
        let mut buf = [0; 1024];
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut buf).unwrap();
            assert!(n > 0, "the request ended early");
            got.extend_from_slice(&buf[..n]);
        }
        let len = body.len();
        write!(
            s,
            "HTTP/1.1 {status}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}"
        )
        .unwrap();
    });
    at
}

#[test]
fn the_real_check_answers_from_a_release_feed() {
    let feed = serve("200 OK", r#"{"tag_name":"v9999.0.0"}"#);
    let Outcome::Newer(release) = checked(feed) else {
        panic!("not found");
    };
    assert_eq!(release.version, "9999.0.0");
    let older = serve("200 OK", r#"{"tag_name":"v0.0.1"}"#);
    assert_eq!(checked(older), Outcome::NoNewer);
    // No release published yet.
    assert_eq!(checked(serve("404 Not Found", "{}")), Outcome::NoNewer);
    // Not a release, and nothing that answers: no result, so none is claimed.
    assert_eq!(checked(serve("200 OK", "<html>")), Outcome::Failed);
    assert_eq!(checked("http://127.0.0.1:9/x".into()), Outcome::Failed);
}

#[test]
fn only_a_loopback_feed_may_be_checked_by_the_development_switch() {
    assert!(loopback("http://127.0.0.1:8123/latest.json"));
    for other in [
        mcl_update::check::LATEST,
        "http://127.0.0.1.example.com/latest.json",
        "http://127.0.0.1:80@example.com/latest.json",
        "http://127.0.0.1",
        "",
    ] {
        assert!(!loopback(other), "{other:?}");
    }
    // The feed's refusal sends the check to the other two: each has to be here.
    let here = || "http://127.0.0.1:8123".to_owned();
    let sources = |feed, web, raw| Sources { feed, web, raw };
    let github = Sources::github();
    assert!(all_loopback(&sources(here(), here(), here())));
    assert!(!all_loopback(&sources(github.feed, here(), here())));
    assert!(!all_loopback(&sources(here(), github.web, here())));
    assert!(!all_loopback(&sources(here(), here(), github.raw)));
}

#[test]
fn the_link_has_one_id_so_its_focus_stays() {
    let mut bar = Bar::new();
    bar.key(Key::Tab, false);
    bar.frame(vec![]);
    let focused = bar.ctx.memory(|m| m.focused());
    assert_eq!(focused, Some(link_id()));
    bar.key(Key::Enter, false);
    bar.answer(newer("10.0.0"));
    assert_eq!(bar.ctx.memory(|m| m.focused()), focused);
}

#[test]
fn the_focus_mark_frames_the_link_for_the_keyboard_only() {
    for t in [&LIGHT, &DARK] {
        let mut bar = Bar::new();
        bar.theme = t;
        bar.frame(vec![]);
        assert_eq!(bar.mark(), None, "at rest");
        bar.key(Key::Tab, false);
        bar.frame(vec![]);
        // Around the link's text: 3 px above it, 2 px left of it.
        let mark = bar.mark().expect("a mark once Tab reached the link");
        let text = bar.seen(LINK_TEXT).pos;
        assert_eq!(mark.min, (text - vec2(2.0, 3.0)).round(), "its corner");
        assert!(mark.contains(bar.on(LINK_TEXT)), "{mark:?}");
        assert!(!mark.contains(bar.on(VERSION)), "{mark:?}");
        // The mouse again: the link keeps the focus, without a mark.
        bar.click(bar.on(LINK_TEXT));
        assert_eq!(bar.ctx.memory(|m| m.focused()), Some(link_id()));
        assert_eq!(bar.mark(), None, "after a click");
        // Enter: the keyboard is in use again; Tab moves on, and the mark goes with the focus.
        bar.key(Key::Enter, false);
        assert!(bar.mark().is_some(), "after Enter");
        bar.ctx.memory_mut(|m| m.surrender_focus(link_id()));
        bar.frame(vec![]);
        assert_eq!(bar.mark(), None, "the focus gone");
    }
}

/// The window sleeps until something happens: the answer itself has to wake it, and to be there
/// when it does.
#[test]
fn the_answer_wakes_the_window() {
    let ctx = egui::Context::default();
    // The first frames ask for more on their own: past them, the window sleeps.
    for _ in 0..3 {
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
    }
    let (woken, wakes) = channel();
    ctx.set_request_repaint_callback(move |_| {
        let _ = woken.send(());
    });
    let closed = "http://127.0.0.1:9".to_owned();
    let sources = Sources {
        feed: serve("200 OK", r#"{"tag_name":"v0.0.1"}"#),
        web: closed.clone(),
        raw: closed,
    };
    let answered = start(&ctx, sources);
    wakes
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the answer wakes the window");
    assert_eq!(answered.try_recv(), Ok(Outcome::NoNewer));
}
