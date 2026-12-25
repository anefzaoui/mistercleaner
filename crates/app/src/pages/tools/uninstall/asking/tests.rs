//! The button, its question and what follows, on the page itself, with a stand-in that notes what
//! it was told to start. Nothing is started.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, pos2};

use super::super::tests::{frame, seen_in};
use super::super::{OFF, OTHERS_OFF, State};
use super::*;

/// The stand-in: what it finds, and the news it gives as the test hands them over.
struct StandIn {
    open: bool,
    raised: bool,
    finds: Result<(), Cant>,
    started: Mutex<Vec<String>>,
    /// For each start in turn.
    news: Mutex<Vec<Receiver<News>>>,
}

impl Desk for StandIn {
    fn is_open(&self) -> bool {
        self.open
    }
    fn raised(&self) -> bool {
        self.raised
    }
    fn look(&self, p: &Program) -> Result<Start, Cant> {
        self.finds.map(|()| demo::start("ask", p))
    }
    fn go(&self, yes: Yes, tell: &dyn Fn(News) -> bool) {
        let name = yes.program().name.clone();
        self.started.lock().unwrap().push(name);
        let mine = self.news.lock().unwrap().remove(0);
        while let Ok(n) = mine.recv() {
            tell(n);
        }
    }
}

struct Page {
    ctx: Context,
    st: State,
    desk: Arc<StandIn>,
    /// Who tells the news of each start.
    tell: Vec<Sender<News>>,
}

/// The page of the made-up programs in this state.
fn made_up(which: &str) -> State {
    let mut st = State {
        asking: Asking::on(Arc::new(MadeUp(which.into()))),
        ..State::default()
    };
    st.made_up(which);
    st
}

fn pressed(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

const UNINSTALL: Pos2 = pos2(940.0, 120.0);

impl Page {
    fn with(open: bool, raised: bool, finds: Result<(), Cant>) -> Page {
        let (tell, news) = [channel(), channel()].into_iter().unzip();
        let desk = Arc::new(StandIn {
            open,
            raised,
            finds,
            started: Mutex::default(),
            news: Mutex::new(news),
        });
        let mut st = State::default();
        st.made_up("1");
        st.asking = Asking::on(desk.clone());
        Page {
            ctx: Context::default(),
            st,
            desk,
            tell,
        }
    }

    fn new() -> Page {
        Page::with(true, false, Ok(()))
    }

    fn draw(&mut self, events: Vec<Event>) -> String {
        frame(&self.ctx, &mut self.st, events).join(" ")
    }

    /// What a screen reader is told; its context has to have it switched on.
    fn nodes(
        &mut self,
        events: Vec<Event>,
    ) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
        self.st.due.still(&self.ctx);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 669.0))),
            events,
            ..Default::default()
        };
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 627.0));
        let st = &mut self.st;
        let mut out = self
            .ctx
            .run_ui(input, |ui| super::super::uninstall(ui, area, st));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("a tree").nodes
    }

    fn select(&mut self, n: usize) {
        let id = self.st.shown[n];
        self.st.table.list.sel.set(id);
        self.draw(vec![]);
    }

    fn click(&mut self, at: Pos2) {
        for pressed in [true, false] {
            let button = Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            };
            self.draw(vec![Event::PointerMoved(at), button]);
        }
    }

    fn key(&mut self, key: Key) {
        self.draw(vec![pressed(key)]);
        self.draw(vec![]);
    }

    /// Draws until `done`: another thread's work is seen, not timed.
    #[track_caller]
    fn until(&mut self, done: impl Fn(&Page) -> bool) {
        let began = Instant::now();
        loop {
            self.draw(vec![]);
            if done(self) {
                return;
            }
            let waited = began.elapsed();
            assert!(waited.as_secs() < 60, "it never came to that");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// The button is pressed for program `n`, and its question is on the page.
    #[track_caller]
    fn asked(&mut self, n: usize) -> String {
        self.select(n);
        self.click(UNINSTALL);
        self.until(|p| !matches!(p.st.asking.at, At::Looking(..)));
        self.draw(vec![])
    }

    fn started(&self) -> Vec<String> {
        self.desk.started.lock().unwrap().clone()
    }

    #[track_caller]
    fn yes(&mut self) {
        let before = self.started().len();
        // From the box itself to its first button.
        self.key(Key::Tab);
        self.key(Key::Enter);
        self.until(|p| p.started().len() > before);
    }

    /// News of the newest start.
    #[track_caller]
    fn told(&mut self, news: News) {
        self.told_of(self.started().len() - 1, news);
    }

    #[track_caller]
    fn told_of(&mut self, n: usize, news: News) {
        let name = short(&self.started()[n], NAME);
        self.tell[n].send(news).unwrap();
        self.until(|p| {
            let mut all = p.st.asking.going.iter();
            all.any(|g| g.name == name && g.last == Some(news))
        });
    }

    fn says(&self) -> String {
        self.st.says().unwrap_or_default()
    }
}

#[test]
fn a_closed_button_says_so_and_does_nothing() {
    let mut page = Page::with(false, false, Ok(()));
    page.select(1);
    page.click(UNINSTALL);
    let drawn = page.draw(vec![]);
    assert!(drawn.contains("Not available yet."), "{drawn}");
    assert!(matches!(page.st.asking.at, At::Nothing));
    // Nor when something else presses it.
    let program = page.st.items[1].program.clone();
    let ctx = page.ctx.clone();
    page.st.asking.press(&ctx, program);
    assert!(matches!(page.st.asking.at, At::Nothing));
    assert!(OFF != OTHERS_OFF && page.started().is_empty());
}

/// The real desk, on this PC, in a Hyper-V machine or not: closed for every test, although it is open
/// for people. (The page as tests make it has the made-up programs' desk.)
#[test]
fn the_page_as_it_comes_is_closed() {
    const { assert!(crate::abilities::UNINSTALL) };
    assert!(!Here.is_open());
    let mut page = Page::new();
    page.st.asking = Asking::on(Arc::new(Here));
    page.select(1);
    page.click(UNINSTALL);
    assert!(matches!(page.st.asking.at, At::Nothing));
    let drawn = page.draw(vec![]);
    assert!(drawn.contains("Not available yet."), "{drawn}");
}

/// The rule itself, not only that a click does nothing: where the closed button is drawn nothing
/// takes one, neither while the page is closed nor of the ones that stay off.
#[test]
fn a_closed_button_takes_no_click() {
    let takes = |page: &Page| {
        page.ctx.viewport(|v| {
            let all = v.prev_pass.widgets.layers().flat_map(|(_, w)| w);
            let mut here = all.filter(|w| w.rect.contains(UNINSTALL));
            here.any(|w| w.enabled && w.sense.contains(egui::Sense::click()))
        })
    };
    let mut page = Page::with(false, false, Ok(()));
    page.select(1);
    assert!(!takes(&page));
    let mut page = Page::new();
    page.select(1);
    assert!(takes(&page), "the test sees a button that is on");
}

/// The question names the program, its publisher and the whole command.
#[test]
fn the_question_says_what_is_started() {
    let mut page = Page::new();
    let drawn = page.asked(1);
    for want in [
        "Uninstall this program?",
        "This is started:",
        "Program: Example Chat",
        "Publisher: Example Software Ltd",
        "Version: 4.10.2",
        "Start uninstaller",
        "Cancel",
        "can't undo this",
        "may begin to remove at once, without another question",
        "Windows may ask you for them",
        "This is what the program's entry names as its uninstaller.",
    ] {
        assert!(drawn.contains(want), "{want} in {drawn}");
    }
    // Broken in lines on the page: without its blanks it is whole.
    let packed = |s: &str| s.split_whitespace().collect::<String>();
    let command = r#""C:\Program Files\Example Chat\uninstall.exe" /remove"#;
    assert!(packed(&drawn).contains(&packed(command)), "{drawn}");
    assert!(page.started().is_empty());
}

#[test]
fn as_administrator_the_question_says_what_it_gets() {
    let mut page = Page::with(true, true, Ok(()));
    let drawn = page.asked(1);
    let drawn = drawn.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(drawn.contains("runs as administrator"), "{drawn}");
    assert!(!drawn.contains("Windows may ask you"), "{drawn}");
}

/// A program that names no publisher: the question says that too.
#[test]
fn a_missing_publisher_is_said() {
    let mut page = Page::new();
    let n = page.st.shown.len();
    let printer = (0..n).find(|n| page.st.items[*n].program.publisher.is_none());
    let drawn = page.asked(printer.unwrap());
    assert!(drawn.contains("Publisher: not named"), "{drawn}");
}

/// Enter, Escape and Cancel start nothing; only the button does, once for each question.
#[test]
fn only_the_button_starts_it() {
    for key in [Key::Enter, Key::Space, Key::Escape] {
        let mut page = Page::new();
        page.asked(1);
        page.key(key);
        page.key(Key::Escape);
        assert!(matches!(page.st.asking.at, At::Nothing), "{key:?}");
        assert!(page.started().is_empty(), "{key:?}");
    }
    let mut page = Page::new();
    page.asked(1);
    page.yes();
    assert_eq!(page.started(), ["Example Chat"]);
    // The next one asks again.
    page.told(News::Not(Not::Refused));
    let drawn = page.asked(2);
    assert!(drawn.contains("Program: Example Writer"), "{drawn}");
    assert_eq!(page.started().len(), 1);
}

/// A screen reader presses by name, wherever something is: under the question Uninstall, the rows and
/// the search box are off, and a press on them does nothing.
#[test]
fn a_reader_presses_nothing_under_the_question() {
    use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
    let mut page = Page::new();
    page.ctx.enable_accesskit();
    page.asked(1);
    let run = Page::nodes;
    let press = |target_node: NodeId| {
        vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]
    };
    let nodes = run(&mut page, vec![]);
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
    let button = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Uninstall"));
    let other = page.st.shown[2];
    let row = crate::list::access::row_id(Id::unique("tools-uninstall"), other).accesskit_id();
    let row = nodes.iter().find(|(id, _)| *id == row);
    let search = nodes
        .iter()
        .find(|(_, n)| matches!(n.role(), Role::TextInput | Role::SearchInput));
    let button = button.expect("the button");
    let before = format!("{:?}", page.st.table.list.sel);
    for (id, n) in [button, row.expect("its row"), search.expect("the box")] {
        assert!(n.is_disabled(), "{:?}", n.label());
        run(&mut page, press(*id));
        run(&mut page, vec![]);
        assert_eq!(format!("{:?}", page.st.table.list.sel), before);
        assert!(
            matches!(page.st.asking.at, At::Asking(_)),
            "{:?}",
            n.label()
        );
        assert!(page.started().is_empty(), "{:?}", n.label());
    }
    // Once it is answered the button is there again.
    page.key(Key::Escape);
    assert!(matches!(page.st.asking.at, At::Nothing));
    run(&mut page, vec![]);
    run(&mut page, press(button.0));
    page.until(|p| matches!(p.st.asking.at, At::Asking(_)));
    assert!(page.started().is_empty());
}

/// None and two selected leave the button off, and so does an uninstaller that is known to be open.
#[test]
fn the_button_waits_for_one_program_and_for_an_open_uninstaller() {
    let mut page = Page::new();
    page.draw(vec![]);
    page.click(UNINSTALL);
    assert!(matches!(page.st.asking.at, At::Nothing));
    let shown = page.st.shown.clone();
    page.st.table.list.sel.apply(crate::list::Pick::All, &shown);
    page.click(UNINSTALL);
    assert!(matches!(page.st.asking.at, At::Nothing));
    page.asked(1);
    page.yes();
    for news in [None, Some(News::Open)] {
        if let Some(news) = news {
            page.told(news);
            let drawn = page.draw(vec![]);
            assert!(drawn.contains("is open."), "{drawn}");
        }
        page.select(2);
        page.click(UNINSTALL);
        assert!(matches!(page.st.asking.at, At::Nothing), "{news:?}");
    }
    assert_eq!(page.started(), ["Example Chat"]);
    page.told(News::Closed {
        listed: Some(true),
        code: Some(0),
    });
    assert_eq!(page.st.asking.off(1), None, "it has closed");
}

/// Where the page draws `label`.
fn place_of(page: &mut Page, label: &str) -> Option<Pos2> {
    page.draw(vec![]);
    let seen = seen_in((1008.0, 669.0), &page.ctx, &mut page.st, vec![]);
    let at = seen.into_iter().find(|s| s.text == label)?;
    // On the page's ground, in the colour that reads there (`theme.rs` holds their contrast).
    assert_eq!(at.fg, theme::get().panel_text);
    Some(at.pos + vec2(8.0, 6.0))
}

/// An uninstaller that never closes, or a start that never answers, doesn't keep the button off for
/// ever: "Don't wait for it" ends the waiting and has the list read again. The uninstaller's own
/// news is still taken in.
#[test]
fn an_uninstaller_that_never_closes_can_be_left() {
    for news in [None, Some(News::Open)] {
        let mut page = Page::new();
        page.draw(vec![]);
        assert_eq!(place_of(&mut page, super::super::DONT_WAIT), None);
        page.asked(1);
        page.yes();
        if let Some(news) = news {
            page.told(news);
        }
        page.select(2);
        assert_eq!(page.st.asking.off(1), Some("An uninstaller is open."));
        let at = place_of(&mut page, super::super::DONT_WAIT).expect("the link");
        page.st.due = Default::default();
        page.st.due.still(&page.ctx);
        page.click(at);
        assert!(page.st.due.is_asked(), "the list is read again");
        page.st.due = Default::default();
        assert!(!page.st.asking.waits(), "{news:?}");
        assert_eq!(page.st.asking.off(1), None, "{news:?}");
        assert_eq!(page.started(), ["Example Chat"], "nothing else happened");
        let says = page.says();
        assert!(
            says.contains("no longer waits for the uninstaller of Example Chat"),
            "{says}"
        );
        assert!(!says.contains("closed"), "{says}");
        assert_eq!(place_of(&mut page, super::super::DONT_WAIT), None);
        // Another one can be asked for and started; what the first one tells later still counts.
        let asked = page.asked(2);
        assert!(
            asked.contains("The uninstaller of Example Chat may still be open."),
            "{asked}"
        );
        page.yes();
        page.st.due = Default::default();
        page.told_of(
            0,
            News::Closed {
                listed: Some(false),
                code: Some(0),
            },
        );
        assert!(page.st.due.is_asked());
        assert!(
            page.says()
                .contains("Example Chat is no longer in the list.")
        );
        page.told_of(
            1,
            News::Closed {
                listed: Some(false),
                code: Some(0),
            },
        );
        let asked = page.asked(2);
        assert!(
            !asked.contains("may still be open"),
            "it has closed: {asked}"
        );
    }
}

/// While the first one's entry is still looked at, another program's question, cancelled or answered
/// with yes, leaves its news standing, and what is told later is taken in.
#[test]
fn another_question_keeps_the_first_ones_news() {
    let closed = |listed| News::Closed {
        listed: Some(listed),
        code: Some(0),
    };
    for yes in [false, true] {
        let mut page = Page::new();
        page.asked(1);
        page.yes();
        page.told(closed(true));
        page.asked(2);
        assert!(page.says().contains("Example Chat is still in the list"));
        match yes {
            true => page.yes(),
            false => page.key(Key::Escape),
        }
        let says = page.says();
        assert!(says.contains("Example Chat is still in the list"), "{says}");
        assert_eq!(says.contains("Example Writer"), yes, "{says}");
        page.st.due = Default::default();
        page.told_of(0, closed(false));
        assert!(page.st.due.is_asked(), "the list is read again");
        let says = page.says();
        assert!(says.contains("Example Chat is no longer in"), "{says}");
        assert_eq!(says.contains("Example Writer"), yes, "{says}");
    }
}

/// Beside the newest there is room for two: the last two.
#[test]
fn the_last_two_before_the_newest_are_said() {
    let mut page = Page::new();
    let one = |name: &str| Going {
        name: name.into(),
        program: None,
        installer: false,
        news: None,
        last: Some(News::Closed {
            listed: Some(true),
            code: Some(0),
        }),
        left: false,
    };
    page.st.asking.going = ["One", "Two", "Three", "Four"].map(one).into();
    let says = page.says();
    assert!(says.contains("and Four is still in the list."), "{says}");
    assert!(
        says.ends_with(" Three is still in the list. Two is still in the list."),
        "{says}"
    );
    assert!(!says.contains("One"), "{says}");
}

/// A reason why another one can't be started doesn't hide the first one's news either.
#[test]
fn another_ones_reason_keeps_the_first_ones_news() {
    let mut page = Page::new();
    page.asked(1);
    page.yes();
    page.told(News::Closed {
        listed: Some(true),
        code: Some(0),
    });
    page.st.asking.at = At::Said(Cant::Script.why().into());
    let says = page.says();
    assert!(says.starts_with(Cant::Script.why()), "{says}");
    assert!(says.ends_with("Example Chat is still in the list."));
}

/// Whatever a program wrote about itself, the command stands first and stays in sight while the
/// rest scrolls, and only it stands under our words.
#[test]
fn an_entry_cant_push_the_command_away_or_pass_for_it() {
    let mut st = made_up("ask-hostile");
    let ctx = Context::default();
    // Low enough for the rest to scroll.
    let size = (1008.0, 280.0);
    let draw = |st: &mut State, events| seen_in(size, &ctx, st, events);
    draw(&mut st, vec![]);
    let opened = draw(&mut st, vec![]);
    let heading = |drawn: &[crate::text::Seen]| {
        let all: Vec<_> = drawn.iter().enumerate().collect();
        let ours = all.iter().filter(|(_, s)| s.text == STARTED);
        let ours: Vec<_> = ours.map(|(n, s)| (*n, s.pos)).collect();
        assert_eq!(ours.len(), 1);
        ours[0]
    };
    let (n, at) = heading(&opened);
    assert!(opened[n + 1].text.starts_with(r#""C:\Users\someone\"#));
    // Nothing else at the left edge begins as our line does, and each lie is one cut line.
    let left = opened.iter().filter(|s| s.pos.x == at.x);
    assert_eq!(left.filter(|s| s.text.contains("is started")).count(), 1);
    let lies = opened.iter().filter(|s| s.pos.x == at.x + LABEL);
    let lies: Vec<_> = lies.map(|s| s.text.as_str()).collect();
    assert_eq!(lies.len(), 3, "{lies:?}");
    assert!(lies.iter().all(|s| s.ends_with('…')), "{lies:?}");
    // Cut to the line's own width, well before the end of what is read out.
    let short = |s: &&str| s.chars().count() < MOST_WRITTEN - 20;
    assert!(lies.iter().all(short), "{lies:?}");
    // Before the program's own words, not after them.
    assert!(opened.iter().position(|s| s.text == "Program:") > Some(n));
    let last = |drawn: &[crate::text::Seen]| {
        let of = drawn.iter().find(|s| s.text.contains("administrator"));
        of.unwrap().pos.y
    };
    for _ in 0..9 {
        draw(&mut st, vec![pressed(Key::PageDown)]);
    }
    let scrolled = draw(&mut st, vec![]);
    assert!(last(&scrolled) < last(&opened), "it did scroll");
    assert_eq!(heading(&scrolled).1, at);
}

/// In a window too low for the whole command the button can't be pressed; in a larger one it can.
#[test]
fn a_command_that_isnt_in_sight_isnt_started() {
    let mut page = Page::new();
    page.asked(1);
    let At::Asking(asked) = &mut page.st.asking.at else {
        panic!("no question");
    };
    asked.question.start.arguments = "/remove-this ".repeat(60);
    // The keys are on the button itself.
    let on_it = |page: &Page| {
        let button = Id::unique("uninstall-question").with("do");
        page.ctx.memory_mut(|m| m.request_focus(button));
    };
    let low = (1008.0, 260.0);
    let mut drawn = String::new();
    for events in [vec![], vec![], vec![pressed(Key::Enter)], vec![]] {
        on_it(&page);
        let seen = seen_in(low, &page.ctx, &mut page.st, events);
        drawn = seen.into_iter().map(|s| s.text + " ").collect();
    }
    assert!(drawn.contains("The window is too small"), "{drawn}");
    assert!(matches!(&page.st.asking.at, At::Asking(a) if !a.readable));
    assert!(page.started().is_empty());
    page.draw(vec![]);
    let drawn = page.draw(vec![]);
    assert!(!drawn.contains("The window is too small"), "{drawn}");
    on_it(&page);
    page.key(Key::Enter);
    page.until(|p| !p.started().is_empty());
}

/// "Mister Cleaner can't undo this" is in sight, whole, whenever the button can be pressed: with a
/// command of any length, all that can be said besides, and scrolled to the end, in every window. In
/// the smallest one people can have, the longest command can still be started. (Light or dark changes no
/// place; the pictures show both.)
#[test]
fn it_is_in_sight_that_it_cant_be_undone() {
    let mut pressable = 0;
    for (command, height) in [1_000, 900, 800, 700, 600, 500, 300, 60]
        .into_iter()
        .flat_map(|c| [669.0, 520.0, 400.0, 300.0, 200.0].map(|h| (c, h)))
    {
        for left in 0..3 {
            let mut st = made_up("ask-most");
            let At::Asking(asked) = &mut st.asking.at else {
                panic!("no question");
            };
            let start = &mut asked.question.start;
            let more = start.command().chars().count() - command;
            let keep = start.arguments.len().saturating_sub(more);
            start.arguments.truncate(keep);
            let one = || Going::made_up("Example Writer", None, Some(News::Open), true);
            st.asking.going = (0..left).map(|_| one()).collect();
            let ctx = Context::default();
            let mut draw = |events| seen_in((1008.0, height), &ctx, &mut st, events);
            draw(vec![]);
            let mut seen = vec![draw(vec![])];
            for _ in 0..9 {
                draw(vec![pressed(Key::PageDown)]);
            }
            seen.push(draw(vec![]));
            let At::Asking(asked) = &st.asking.at else {
                panic!("no question");
            };
            let what = format!("{command} characters, {height} high, {left} left open");
            assert!(asked.readable || height < 669.0, "{what}: can't be pressed");
            if !asked.readable {
                continue;
            }
            pressable += 1;
            for seen in seen {
                let view = |s: &&crate::text::Seen| {
                    s.pos.y >= s.clip.min.y && s.pos.y + dialog::LINE <= s.clip.max.y
                };
                let seen: Vec<_> = seen.iter().filter(view).map(|s| &*s.text).collect();
                let seen = seen.join(" ");
                assert!(
                    seen.contains("Mister Cleaner can't undo this. To have the program back, install it again."),
                    "{what}: {seen}"
                );
            }
        }
    }
    assert!(pressable > 30, "{pressable}");
}

/// A screen reader hears it before the command, and comes to it before the button.
#[test]
fn a_reader_hears_first_that_it_cant_be_undone() {
    use egui::accesskit::Role;
    let mut page = Page::new();
    page.ctx.enable_accesskit();
    page.asked(1);
    let nodes = page.nodes(vec![]);
    let (_, dialog) = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Dialog)
        .expect("the question");
    let said = dialog.description().expect("its words");
    assert!(
        said.starts_with("Mister Cleaner can't undo this."),
        "{said}"
    );
    // In the order it is read: each part, then what is in it.
    let mut read: Vec<&str> = Vec::new();
    let mut todo: Vec<_> = dialog.children().iter().rev().collect();
    while let Some(id) = todo.pop() {
        let (_, node) = nodes.iter().find(|(n, _)| n == id).expect("a part");
        read.extend(node.label().or(node.value()));
        todo.extend(node.children().iter().rev());
    }
    let place = |what: &str| read.iter().position(|s| s.starts_with(what));
    let undo = place("Mister Cleaner can't undo this.").expect("a line of its own");
    assert!(undo < place(STARTED).expect("the command"), "{read:?}");
    assert!(
        undo < place("Start uninstaller").expect("the button"),
        "{read:?}"
    );
}

/// For a product of Windows' installer its own name for it is in the question.
#[test]
fn a_product_goes_by_windows_installers_name_too() {
    let mut st = made_up("ask-product");
    let ctx = Context::default();
    frame(&ctx, &mut st, vec![]);
    let drawn = frame(&ctx, &mut st, vec![]).join(" ");
    assert!(drawn.contains("Windows Installer: Example Chat"), "{drawn}");
    assert!(drawn.contains("This is Windows' own installer"), "{drawn}");
    assert!(!drawn.contains("entry names as"), "{drawn}");
}

/// Why nothing is started stands beside the list, and there is no question.
#[test]
fn a_reason_is_said_instead_of_a_question() {
    let mut page = Page::with(true, false, Err(Cant::Script));
    let drawn = page.asked(1);
    assert!(!drawn.contains("Start uninstaller"), "{drawn}");
    assert_eq!(page.st.says().as_deref(), Some(Cant::Script.why()));
    assert!(page.started().is_empty());
}

/// Each end in its own words, and the list is read again when an uninstaller has closed.
#[test]
fn what_became_of_it_is_said() {
    let closed = |listed, code| News::Closed { listed, code };
    for (news, want) in [
        (News::Open, "is open. Follow its window."),
        (
            closed(Some(false), Some(0)),
            "Example Chat is no longer in the list.",
        ),
        (
            closed(Some(true), Some(0)),
            "is still in the list. It may have been cancelled",
        ),
        (
            closed(Some(true), None),
            "can't see whether it has finished. The program is still in the list.",
        ),
        (
            closed(None, None),
            "can't see whether it has finished, so the list is read again.",
        ),
        (
            closed(None, Some(0)),
            "isn't known: its entry couldn't be read",
        ),
        (
            News::Not(Not::Refused),
            "wasn't started: Windows didn't get your permission.",
        ),
        (
            News::Not(Not::Failed(5)),
            "didn't start. Windows' error: 5.",
        ),
        (News::Not(Not::Closed), "doesn't start uninstallers yet"),
        (
            News::Not(Not::Cant(Cant::Changed)),
            "Nothing was started. This program's entry has changed",
        ),
    ] {
        let mut page = Page::new();
        page.asked(1);
        page.yes();
        page.told(news);
        let says = page.says();
        assert!(says.contains(want), "{want} in {says}");
        let known = matches!(news, News::Closed { code: Some(_), .. });
        assert!(known || !says.contains("closed"), "{says}");
        let reads = matches!(news, News::Closed { .. });
        assert_eq!(page.st.due.is_asked(), reads, "{news:?}");
    }
}

/// A program that is gone while its uninstaller stays open: that is said and the list is read again,
/// also when it comes back; the button waits until the person doesn't.
#[test]
fn a_program_that_went_before_its_uninstaller_closed_is_said() {
    let mut page = Page::new();
    page.draw(vec![]);
    page.asked(1);
    page.yes();
    page.told(News::Open);
    assert!(!page.st.due.is_asked());
    for (news, want) in [
        (News::Gone, "but its uninstaller is still open."),
        (News::Open, "is open. Follow its window."),
        (News::Gone, "but its uninstaller is still open."),
    ] {
        page.st.due = Default::default();
        page.told(news);
        assert!(page.says().contains(want), "{want} in {}", page.says());
        assert!(page.st.due.is_asked(), "{news:?}: the list is read again");
        assert!(page.st.asking.waits(), "{news:?}");
        assert_eq!(page.st.asking.off(1), Some("An uninstaller is open."));
    }
    let at = place_of(&mut page, super::super::DONT_WAIT).expect("the link");
    page.click(at);
    assert!(!page.st.asking.waits());
    let says = page.says();
    assert!(says.contains("no longer in the list"), "{says}");
    assert!(says.contains("may still be open"), "{says}");
    // Nobody tells more: what is known of the program stays.
    page.tell.clear();
    page.until(|p| p.st.asking.going[0].news.is_none());
    assert_eq!(page.says(), "Example Chat is no longer in the list.");
}

/// An update may write itself under a new key and take the old one out: the name is still in the list,
/// so only the entry is said to be gone. The same name with the same entry is the program itself, in a
/// list that wasn't read again yet.
#[test]
fn an_entry_that_went_while_its_name_stays_is_told_as_that() {
    /// What is said once the list, read again after such news, has the new entry too.
    fn says_with(page: &mut Page, new_entry: bool) -> String {
        if new_entry {
            let mut items = page.st.items.iter();
            let old = items.find(|i| i.program.name == "Example Chat").unwrap();
            let mut program = old.program.clone();
            program.at.1.push_str(" 2");
            page.st.items.push(super::super::Item {
                id: 9999,
                program,
                icon: None,
                unknown: super::super::Known::default(),
            });
        }
        page.says()
    }
    for new_entry in [false, true] {
        let mut page = Page::new();
        page.asked(1);
        page.yes();
        page.told(News::Open);
        page.told(News::Gone);
        let says = says_with(&mut page, new_entry);
        let gone = "Example Chat is no longer in the list, but";
        assert!(says.contains(gone), "{says}");
        assert_eq!(says.starts_with("This entry of "), new_entry, "{says}");
        page.told(News::Closed {
            listed: Some(false),
            code: Some(0),
        });
        let says = says_with(&mut page, new_entry);
        let another = says.contains("Another one of that name is");
        assert_eq!(another, new_entry, "{says}");
        let gone = "Example Chat is no longer in the list.";
        assert!(says.contains(gone), "{says}");
    }
}

/// Names of several words, longer than is shown; capitals take the most room.
const LONG: [&str; 2] = [
    "Example Office Suite Professional Plus 2026 for Everyone",
    "EXAMPLE COMMUNICATION WORKBENCH MAXIMUM COMMANDER",
];

/// Where the words beside the list end in the smallest window, where the button under them begins,
/// and whether "Don't wait for it" is there.
fn column(page: &mut Page) -> (f32, f32, bool) {
    let seen = seen_in((1008.0, 669.0), &page.ctx, &mut page.st, vec![]);
    let beside = |t: &&crate::text::Seen| t.pos.x >= 870.0 && t.pos.y >= 310.0;
    let (mut end, mut save, mut link) = (0.0f32, 0.0, false);
    for t in seen.iter().filter(beside) {
        link |= t.text == super::super::DONT_WAIT;
        if t.text == "Save to text file..." {
            save = t.pos.y - 10.0;
        } else {
            end = end.max(t.pos.y + 14.0);
        }
    }
    (end, save, link)
}

/// In the smallest window, with names as long as they are shown: whatever is said of the newest and
/// of two before it ends above the column's last button, the link under it too. The line on Store
/// apps gives way.
#[test]
fn what_is_said_fits_in_the_smallest_window() {
    let closed = |listed, code| News::Closed { listed, code };
    let news = [
        None,
        Some(News::Open),
        Some(News::Gone),
        Some(News::Not(Not::Refused)),
        Some(News::Not(Not::Failed(1_234_567))),
        Some(News::Not(Not::Cant(Cant::Changed))),
        Some(closed(Some(false), Some(0))),
        Some(closed(Some(false), Some(3010))),
        Some(closed(Some(true), Some(0))),
        Some(closed(Some(true), Some(1602))),
        Some(closed(Some(true), Some(1618))),
        Some(closed(Some(true), Some(3010))),
        Some(closed(Some(true), None)),
        Some(closed(None, Some(0))),
        Some(closed(None, None)),
    ];
    let mut lowest = 0.0f32;
    for name in LONG {
        let mut page = Page::new();
        page.draw(vec![]);
        // Another program of the same name is in the list.
        page.st.items[0].program.name = name.into();
        let mut gone = page.st.items[0].program.clone();
        gone.at.1.push_str(" old");
        let one = |last, left, another: bool| Going {
            program: another.then(|| gone.clone()),
            ..Going::made_up(name, Some("x"), last, left)
        };
        for last in news {
            for (left, another) in [(false, false), (false, true), (true, false), (true, true)] {
                for before in news {
                    let earlier = || one(before, true, another);
                    page.st.asking.going = vec![earlier(), earlier(), one(last, left, another)];
                    let waits = page.st.asking.waits();
                    let (end, save, link) = column(&mut page);
                    assert_eq!(link, waits);
                    let says = page.says();
                    assert!(end > 314.0 && end <= save, "{end} of {save}: {says}");
                    lowest = lowest.max(end);
                }
            }
        }
    }
    // The longest does come near the end, so the test sees the words.
    assert!(lowest > 480.0, "{lowest}");
}

/// So do the longest reasons why nothing was started, with news of two before them.
#[test]
fn the_longest_reasons_fit_too() {
    let mut page = Page::new();
    page.draw(vec![]);
    for why in [
        Cant::Script,
        Cant::Tool,
        Cant::InWindows,
        Cant::Silent,
        Cant::NoProduct,
        Cant::OtherProduct,
        Cant::Raised,
        Cant::RaisedArgument,
    ] {
        let one = |name| Going::made_up(name, None, Some(News::Open), true);
        page.st.asking.going = LONG.map(one).into();
        page.st.asking.at = At::Said(why.why().into());
        let (end, save, _) = column(&mut page);
        let says = page.says();
        assert!(end > 314.0 && end <= save, "{end} of {save}: {says}");
    }
}

/// Windows' installer closes with numbers that say more; another program's numbers say nothing.
#[test]
fn windows_installers_numbers_are_told() {
    let says = |installer, listed, code| {
        let last = News::Closed {
            listed: Some(listed),
            code: Some(code),
        };
        Going {
            name: "Example".into(),
            program: None,
            installer,
            news: None,
            last: Some(last),
            left: false,
        }
        .says(&|_| false)
    };
    assert!(says(true, true, 1602).contains("was cancelled"));
    assert!(says(true, true, 1618).contains("busy with another program"));
    assert!(says(true, true, 1618).contains("restart Windows first"));
    assert!(says(true, true, 3010).contains("restart"));
    assert!(says(true, false, 1641).contains("restart"));
    for code in [1602, 1618, 3010] {
        assert!(says(false, true, code).contains("may have been"), "{code}");
    }
}

/// A start whose thread ended without a word is neither open nor closed nor a success.
#[test]
fn an_end_without_a_word_is_not_known() {
    for (open, want) in [
        (false, "was started isn't known"),
        (
            true,
            "can't see whether it has finished, so the list is read",
        ),
    ] {
        let mut page = Page::new();
        page.asked(1);
        page.yes();
        if open {
            page.told(News::Open);
        }
        page.tell.clear();
        page.until(|p| p.st.asking.going[0].news.is_none());
        let says = page.says();
        assert!(says.contains(want) && !says.contains("closed"), "{says}");
        assert_eq!(page.st.due.is_asked(), open);
        assert_eq!(page.st.asking.off(1), None);
    }
}

/// The made-up copy for pictures finds something for each program, and has nothing to start with.
#[test]
fn each_picture_shows_its_state() {
    for (which, want) in [
        ("ready", "aren't available yet"),
        ("ask", "Start uninstaller"),
        ("ask-long", "Start uninstaller"),
        ("ask-raised", "runs as administrator"),
        ("ask-hostile", "remove-everything.exe"),
        ("ask-product", "Windows Installer:"),
        ("ask-left", "Two at once"),
        ("cant", "more than one program"),
        ("silent", "removes it without"),
        ("cant-raised", "started as"),
        ("unseen", "whether it has"),
        ("second", "Example Writer is"),
        ("open", "Don't wait for it"),
        ("open-gone", "but its uninstaller is still"),
        ("left", "no longer"),
        ("left-gone", "which may still be open"),
        ("gone", "no longer in"),
        ("another", "Another one of that"),
        ("still", "still in the"),
        ("busy", "restart Windows"),
        ("unknown", "isn't known"),
        ("refused", "your permission"),
    ] {
        assert!(demo::STARTS.contains(&which));
        let mut st = made_up(which);
        let ctx = Context::default();
        frame(&ctx, &mut st, vec![]);
        let drawn = frame(&ctx, &mut st, vec![]).join(" ");
        assert!(drawn.contains(want), "{which}: {want} in {drawn}");
    }
}
