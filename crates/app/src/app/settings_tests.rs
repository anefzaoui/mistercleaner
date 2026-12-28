//! The settings bound to the window (#16), as a person meets them: the whole window drawn without
//! a screen, clicked and typed at, on a data folder of the test's own; then started again on it.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton};
use mcl_settings::{Store, Timing};

use super::*;
use crate::nav::Section;
use crate::notice::{Act, button_id};
use crate::pages::options::{NOT_KEPT, NOT_YET, theme_id};
use crate::pages::soon::NOT_BUILT;
use crate::prefs::Prefs;
use crate::theme::Choice;

/// A window on the data folder `dir`, as `lib.rs` makes it: `asked` is what the command line
/// says.
struct Window {
    app: App,
    ctx: egui::Context,
}

type Asked<'a> = (Option<&'a str>, Option<Choice>);

const NOTHING: Asked = (None, None);

impl Window {
    fn open(dir: &Path, asked: Asked) -> Window {
        let at_once = Timing {
            settle: Duration::ZERO,
            longest: Duration::ZERO,
        };
        Window::with(Store::open_timed(dir, at_once), asked, false, None)
    }

    /// `crashed`: a crash report waits. `sysinfo`: what System Info reads, in place of this PC.
    fn with(
        store: Store<mcl_settings::Settings>,
        asked: Asked,
        crashed: bool,
        sysinfo: Option<crate::pages::sysinfo::State>,
    ) -> Window {
        let mut prefs = Prefs::with(store);
        let theme = asked.1.or_else(|| prefs.theme()).unwrap_or_default();
        let start = asked.0.and_then(crate::nav::target);
        let last = prefs.section(crashed);
        let mut app = App::new(start.or(last), theme);
        if let Some(sysinfo) = sysinfo {
            app.state.sysinfo = sysinfo;
        }
        app.keep_in(prefs);
        let mut window = Window {
            app,
            ctx: egui::Context::default(),
        };
        window.frame(vec![]);
        window
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(m::CLIENT_W, m::CLIENT_H),
            )),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let mut out = self.ctx.run_ui(input, |ui| self.app.window(ui));
        out.textures_delta.clear();
        text::take_drawn().into_iter().map(|d| d.text).collect()
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    /// Where `id` is on the page now.
    fn place(&mut self, id: egui::Id) -> Rect {
        // egui answers from the frame before the last one: two that are the same.
        self.frame(vec![]);
        self.frame(vec![]);
        self.ctx.read_response(id).expect("on the page").rect
    }

    fn click_on(&mut self, id: egui::Id) {
        let at = self.place(id).center();
        self.click(at);
    }

    fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    /// Tab to `id`, then press `key` on it.
    fn tab_to_and_press(&mut self, id: egui::Id, key: Key) {
        for _ in 0..100 {
            if self.ctx.memory(|m| m.focused()) == Some(id) {
                self.press(key);
                self.frame(vec![]);
                return;
            }
            self.press(Key::Tab);
        }
        panic!("Tab never reaches it");
    }

    /// Frames until `done` says so of the texts drawn (the writer thread has its own time).
    fn until(&mut self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let drawn = self.frame(vec![]).join(" ");
            if done(&drawn) {
                return drawn;
            }
            assert!(Instant::now() < end, "never {what}: {drawn}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn drawn(&mut self) -> String {
        self.frame(vec![]).join(" ")
    }

    /// The window closes, as eframe says it to the app; then what it didn't see saved within its few
    /// seconds is waited for, as the program does before it ends (#352).
    fn close(mut self) {
        let last = self.app.prefs.last_call();
        eframe::App::on_exit(&mut self.app, None);
        if let Some(last) = last {
            assert!(last.save(Duration::from_secs(60)), "not saved");
        }
    }
}

fn file(dir: &Path) -> std::path::PathBuf {
    dir.join("settings.json")
}

fn saved(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(file(dir)).unwrap()).unwrap()
}

const OPTIONS: Asked = (Some("options/settings"), None);

/// A click on each theme uses it at once and at the next start.
#[test]
fn a_clicked_theme_is_used_at_once_and_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    for c in [Choice::Dark, Choice::Light, Choice::System] {
        let mut w = Window::open(dir.path(), OPTIONS);
        w.click_on(theme_id(c));
        assert_eq!(w.app.state.theme, c, "at once");
        w.close();
        assert_eq!(saved(dir.path())["theme"], c.id());
        assert_eq!(
            Window::open(dir.path(), NOTHING).app.state.theme,
            c,
            "next start"
        );
    }
}

#[test]
fn a_theme_is_picked_with_the_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    for (c, key) in [
        (Choice::Dark, Key::Space),
        (Choice::Light, Key::Enter),
        (Choice::System, Key::Space),
    ] {
        let mut w = Window::open(dir.path(), OPTIONS);
        w.tab_to_and_press(theme_id(c), key);
        assert_eq!(w.app.state.theme, c);
        w.close();
        assert_eq!(saved(dir.path())["theme"], c.id());
    }
}

/// The section gone to, by a click in the sidebar, by the page list or by a second launch, is the
/// next start's.
#[test]
fn the_next_start_opens_where_the_person_last_went() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.section_id(), "health", "a first start");
    let tools = m::sidebar_item(Section::Tools as usize) + 40.0;
    w.click(pos2(m::SIDEBAR_CX, tools));
    w.close();
    assert_eq!(saved(dir.path())["last_section"], "tools/uninstall");

    let mut w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.section_id(), "tools/uninstall");
    // The page list's third button.
    w.click(pos2(m::SIDEBAR_W + 60.0, m::HEADER_H + 35.0 * 2.0 + 17.0));
    w.close();

    let mut w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.section_id(), "tools/startup");
    w.app.select(Section::Registry, None);
    w.frame(vec![]);
    w.close();
    let w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.section_id(), "registry");
}

/// What the command line asks for is this run's: nothing is written until the person picks
/// something, and then only that.
#[test]
fn the_command_line_changes_no_setting() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), (Some("options/settings"), Some(Choice::Dark)));
    w.frame(vec![]);
    w.close();
    assert!(!file(dir.path()).exists(), "written without a change");

    let mut w = Window::open(dir.path(), (Some("options/settings"), Some(Choice::Dark)));
    w.app.select(Section::Registry, None);
    w.frame(vec![]);
    w.close();
    assert_eq!(saved(dir.path())["last_section"], "registry");
    assert_eq!(saved(dir.path())["theme"], serde_json::Value::Null);
}

/// A theme or a section only a newer version has: the defaults, and the file keeps them.
#[test]
fn an_unknown_theme_or_section_is_left_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let json = r#"{ "version": 1, "theme": "contrast", "last_section": "defrag" }"#;
    std::fs::write(file(dir.path()), json).unwrap();
    let mut w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.state.theme, Choice::System);
    assert_eq!(w.app.section_id(), "health");
    w.app.select(Section::Registry, None);
    w.frame(vec![]);
    w.close();
    assert_eq!(saved(dir.path())["theme"], "contrast");
}

/// A newer version's settings: the window says so, the control shows that nothing is kept, and
/// the way out keeps the old file and the choices in use.
#[test]
fn a_file_read_in_part_is_said_and_has_a_way_out() {
    for by_keyboard in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let newer = br#"{ "version": 2, "theme": "dark", "language": ["de"] }"#;
        std::fs::write(file(dir.path()), newer).unwrap();
        let mut w = Window::open(dir.path(), OPTIONS);
        assert_eq!(w.app.state.theme, Choice::Dark, "what can be read is used");
        let drawn = w.drawn();
        assert!(drawn.contains("newer version of Mister Cleaner"), "{drawn}");
        assert!(drawn.contains("the old files are kept"), "{drawn}");
        assert!(drawn.contains(NOT_KEPT), "{drawn}");
        // A choice made meanwhile is used, and nothing is written.
        w.click_on(theme_id(Choice::Light));
        assert_eq!(std::fs::read(file(dir.path())).unwrap(), newer);

        let way_out = button_id(Act::StartFresh.label());
        if by_keyboard {
            w.tab_to_and_press(way_out, Key::Enter);
        } else {
            w.click_on(way_out);
        }
        let drawn = w.until("started anew", |d| d.contains("started new settings"));
        assert!(!drawn.contains(NOT_KEPT), "{drawn}");
        assert!(!drawn.contains("newer version"), "{drawn}");
        w.close();
        assert_eq!(saved(dir.path())["theme"], "light");
        let old: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".old-"))
            .map(|e| std::fs::read(e.path()).unwrap())
            .collect();
        assert_eq!(old, [newer.to_vec()], "the old file is kept");
        let mut w = Window::open(dir.path(), OPTIONS);
        let drawn = w.drawn();
        assert!(!drawn.contains("Close"), "no notice any more: {drawn}");
    }
}

/// A damaged file is said once: closed, and not at the next start.
#[test]
fn a_damaged_file_is_said_and_the_notice_closes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file(dir.path()), b"{ damaged").unwrap();
    let mut w = Window::open(dir.path(), OPTIONS);
    let drawn = w.drawn();
    assert!(drawn.contains("was damaged"), "{drawn}");
    assert!(!drawn.contains(Act::StartFresh.label()), "{drawn}");
    assert!(!drawn.contains(NOT_KEPT), "{drawn}");
    w.tab_to_and_press(button_id("Close"), Key::Space);
    let drawn = w.drawn();
    assert!(!drawn.contains("was damaged"), "{drawn}");
    w.click_on(theme_id(Choice::Dark));
    w.close();
    let mut w = Window::open(dir.path(), OPTIONS);
    let drawn = w.drawn();
    assert!(!drawn.contains("damaged"), "{drawn}");
    assert_eq!(w.app.state.theme, Choice::Dark);
}

/// A save that fails is said once, the control shows it, and Try again saves once it can.
#[test]
fn a_failed_save_is_said_once_and_shown_until_one_works() {
    let tmp = tempfile::tempdir().unwrap();
    // A file where the data folder should be: every save fails.
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut w = Window::open(&dir, OPTIONS);
    assert!(!w.drawn().contains(NOT_YET));
    w.click_on(theme_id(Choice::Dark));
    let drawn = w.until("said", |d| d.contains("couldn't be saved"));
    assert_eq!(w.app.state.theme, Choice::Dark, "in use all the same");
    assert!(drawn.contains("couldn't be saved"));
    assert!(w.drawn().contains(NOT_YET));
    // Closed, then another change fails: not said again, still shown.
    w.click_on(button_id("Close"));
    w.click_on(theme_id(Choice::Light));
    w.app.prefs.settled();
    let drawn = w.drawn();
    let drawn = drawn + &w.drawn();
    assert!(!drawn.contains("couldn't be saved"), "{drawn}");
    assert!(drawn.contains(NOT_YET), "{drawn}");
    // The folder is there again: the next change is saved, and nothing says otherwise.
    std::fs::remove_file(&dir).unwrap();
    w.click_on(theme_id(Choice::Dark));
    w.until("kept again", |d| !d.contains(NOT_YET));
    w.close();
    assert_eq!(saved(&dir)["theme"], "dark");
}

#[test]
fn try_again_saves_the_change_that_failed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut w = Window::open(&dir, OPTIONS);
    w.click_on(theme_id(Choice::Dark));
    w.until("said", |d| d.contains("couldn't be saved"));
    w.click_on(button_id(Act::SaveAgain.label()));
    w.app.prefs.settled();
    w.until("said again: the person asked", |d| {
        d.contains("couldn't be saved")
    });
    std::fs::remove_file(&dir).unwrap();
    w.tab_to_and_press(button_id(Act::SaveAgain.label()), Key::Enter);
    w.app.prefs.settled();
    let drawn = w.drawn() + &w.drawn();
    assert!(!drawn.contains("couldn't be saved"), "{drawn}");
    assert!(!drawn.contains(NOT_YET), "{drawn}");
    assert_eq!(saved(&dir)["theme"], "dark");
}

/// A save that failed is tried once more as the window closes.
#[test]
fn a_failed_save_is_tried_again_at_the_end() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut w = Window::open(&dir, OPTIONS);
    w.click_on(theme_id(Choice::Dark));
    w.until("said", |d| d.contains("couldn't be saved"));
    std::fs::remove_file(&dir).unwrap();
    w.close();
    assert_eq!(saved(&dir)["theme"], "dark");
}

/// With nothing to say, the page starts where it was measured; under a notice, right below it.
#[test]
fn a_notice_moves_the_page_down_and_closing_it_moves_it_back() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(file(dir.path()), b"{ damaged").unwrap();
    let mut w = Window::open(dir.path(), OPTIONS);
    let measured = m::HEADER_H + 92.0;
    let below = w.place(theme_id(Choice::Dark)).min.y - measured;
    assert!(below >= 60.0, "{below}");
    w.click_on(button_id("Close"));
    assert_eq!(w.place(theme_id(Choice::Dark)).min.y, measured);
}

/// Slow to write by itself: what is saved within a test was hurried.
const NEVER: Timing = Timing {
    settle: Duration::from_secs(3600),
    longest: Duration::from_secs(3600),
};

/// No start asks a device by itself: every section and page saved in the settings, by the app or
/// by hand, with System Info's live reader and its drives' reader counted, both made up; then the
/// Storage page, which the person goes to, for contrast.
#[cfg(windows)]
#[test]
fn a_start_on_the_saved_section_asks_no_drive() {
    use mcl_sysinfo::{live::Live, storage};
    use std::sync::atomic::{AtomicU32, Ordering};
    static AT_START: AtomicU32 = AtomicU32::new(0);
    static DRIVES_AT_START: AtomicU32 = AtomicU32::new(0);
    static BY_HAND: AtomicU32 = AtomicU32::new(0);
    static DRIVES_BY_HAND: AtomicU32 = AtomicU32::new(0);
    fn counts(on: &'static AtomicU32) -> Box<dyn FnMut() -> Live> {
        Box::new(move || {
            on.fetch_add(1, Ordering::SeqCst);
            Live::default()
        })
    }
    fn drives(on: &'static AtomicU32) -> Box<dyn FnMut(storage::Depth, bool) -> storage::Snapshot> {
        Box::new(move |_, _| {
            on.fetch_add(1, Ordering::SeqCst);
            storage::Snapshot {
                drives: Ok(Vec::new()),
                volumes: Ok(Vec::new()),
            }
        })
    }
    let dir = tempfile::tempdir().unwrap();
    let mut saved: Vec<String> = vec!["sysinfo/nothing".into()];
    for s in Section::ALL {
        saved.push(s.id().to_owned());
        let pages = s.pages().iter();
        saved.extend(pages.map(|p| format!("{}/{}", s.id(), p.id)));
    }
    for id in &saved {
        let json = format!(r#"{{ "version": 1, "last_section": "{id}" }}"#);
        std::fs::write(file(dir.path()), json).unwrap();
        let reader =
            crate::pages::sysinfo::read_by(|| counts(&AT_START), || drives(&DRIVES_AT_START));
        let store = Store::open_timed(dir.path(), NEVER);
        let mut w = Window::with(store, NOTHING, false, Some(reader));
        w.frame(vec![]);
        if id.starts_with("sysinfo") || id.starts_with("debloat") {
            assert_eq!(w.app.section_id(), "health", "{id}");
        } else {
            assert!(w.app.section_id().starts_with(id.as_str()), "{id}");
        }
    }
    let reader = crate::pages::sysinfo::read_by(|| counts(&BY_HAND), || drives(&DRIVES_BY_HAND));
    let store = Store::open_timed(dir.path(), NEVER);
    let mut w = Window::with(store, NOTHING, false, Some(reader));
    w.app.select(Section::SysInfo, Some("storage"));
    w.until("asked", |_| DRIVES_BY_HAND.load(Ordering::SeqCst) > 0);
    assert!(BY_HAND.load(Ordering::SeqCst) > 0);
    assert_eq!(DRIVES_AT_START.load(Ordering::SeqCst), 0);
    assert_eq!(AT_START.load(Ordering::SeqCst), 0);
}

/// A crash or freeze report waits: the saved section may be what did it. This start opens the
/// first section, and so does the next.
#[test]
fn after_a_crash_the_saved_section_is_not_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let json = r#"{ "version": 1, "theme": "dark", "last_section": "tools/startup" }"#;
    std::fs::write(file(dir.path()), json).unwrap();
    let w = Window::with(Store::open_timed(dir.path(), NEVER), NOTHING, true, None);
    assert_eq!(w.app.section_id(), "health");
    assert_eq!(w.app.state.theme, Choice::Dark, "the rest is kept");
    w.close();
    let w = Window::open(dir.path(), NOTHING);
    assert_eq!(w.app.section_id(), "health");
    assert_eq!(w.app.state.theme, Choice::Dark);
}

/// A theme this run was only started with becomes the person's when they pick it.
#[test]
fn the_theme_of_the_command_line_is_kept_once_picked() {
    let dir = tempfile::tempdir().unwrap();
    let asked = (Some("options/settings"), Some(Choice::Dark));
    let mut w = Window::open(dir.path(), asked);
    w.click_on(theme_id(Choice::Dark));
    w.close();
    assert_eq!(saved(dir.path())["theme"], "dark");
}

/// One session's end at a time: who hears of it is the whole program's.
#[cfg(windows)]
static SESSION: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Waits until the file on the disk has this theme, however slow the disk is.
#[cfg(windows)]
fn until_saved(dir: &Path, theme: &str) {
    let start = std::time::Instant::now();
    let has = || {
        let bytes = std::fs::read(file(dir)).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        Some(json["theme"] == theme)
    };
    while has() != Some(true) {
        let waited = start.elapsed();
        assert!(waited < Duration::from_secs(60), "{theme} never saved");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Windows ends the session just after a change: its question has it saved, and the end a change
/// made after the question. The window isn't closed here, and no change settles by itself: only
/// Windows' two messages can have it saved.
#[cfg(windows)]
#[test]
fn a_change_just_before_sign_out_is_saved() {
    let _one = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_timed(dir.path(), NEVER);
    let mut w = Window::with(store, OPTIONS, false, None);
    w.app.prefs.save_at_session_end();
    w.click_on(theme_id(Choice::Dark));
    assert!(!file(dir.path()).exists());
    crate::win32::end_session_of_a_window(|| {
        until_saved(dir.path(), "dark");
        w.click_on(theme_id(Choice::Light));
        assert_eq!(saved(dir.path())["theme"], "dark");
    });
    until_saved(dir.path(), "light");
}

/// The process may be gone once the end is answered, so a slow disk is waited for, here one that
/// holds the write for a second and a half: the change is on the disk by then, or it had its three
/// seconds (where this computer's own disk is slow as well).
#[cfg(windows)]
#[test]
fn the_sessions_end_waits_for_a_slow_disk() {
    let _one = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_held(dir.path(), NEVER, || {
        std::thread::sleep(Duration::from_millis(1500));
    });
    let mut w = Window::with(store, OPTIONS, false, None);
    w.app.prefs.save_at_session_end();
    let mut start = std::time::Instant::now();
    crate::win32::end_session_of_a_window(|| {
        w.click_on(theme_id(Choice::Dark));
        start = std::time::Instant::now();
    });
    let waited = start.elapsed();
    assert!(
        file(dir.path()).exists() || waited >= Duration::from_secs(3),
        "given up after {waited:?}"
    );
    until_saved(dir.path(), "dark");
}

/// A disk that holds the write for longer than the closing window waits: the program waits on after
/// the window has gone, and the change is there when it ends (#352). Here for up to a minute: this
/// computer's own disk may be busy as well.
#[cfg(windows)]
#[test]
fn a_save_the_closing_window_gave_up_is_waited_for() {
    let _one = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let (let_go, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    let store = Store::open_held(dir.path(), NEVER, move || {
        let _ = held.lock().unwrap().recv();
    });
    let mut w = Window::with(store, OPTIONS, false, None);
    w.app.prefs.save_at_session_end();
    w.click_on(theme_id(Choice::Dark));
    eframe::App::on_exit(&mut w.app, None);
    assert!(!file(dir.path()).exists(), "the disk holds it");
    drop(let_go);
    crate::prefs::the_rest_saved(Duration::from_secs(60));
    assert_eq!(saved(dir.path())["theme"], "dark");
}

/// A window with nothing to draw is woken when a save ends, to say that it failed.
#[test]
fn the_window_is_woken_when_a_save_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut w = Window::open(&dir, OPTIONS);
    w.app.prefs.settled();
    w.app.prefs.window_is(&w.ctx);
    w.click_on(theme_id(Choice::Dark));
    // Frames until nothing asks for one more; the save may have ended in one of them.
    w.app.prefs.settled();
    for _ in 0..5 {
        w.frame(vec![]);
    }
    let (woken, wakes) = std::sync::mpsc::channel();
    w.ctx.set_request_repaint_callback(move |_| {
        let _ = woken.send(std::thread::current().name().map(str::to_owned));
    });
    w.app.prefs.asked(crate::notice::Asked::Do(Act::SaveAgain));
    let by = wakes.recv_timeout(Duration::from_secs(60)).expect("woken");
    assert_eq!(by.as_deref(), Some("settings saver"));
}

/// A long notice is cut, never the line that says what its button does.
#[test]
fn a_long_notice_keeps_the_line_about_its_button() {
    let mut w = Window::open(tempfile::tempdir().unwrap().path(), OPTIONS);
    w.app.prefs.bar.put(crate::notice::Notice {
        about: crate::notice::About::Found,
        text: "word ".repeat(400),
        hint: Some("What the button does."),
        act: Some(Act::StartFresh),
    });
    let drawn = w.drawn();
    assert!(drawn.contains("(the log has the rest)"), "{drawn}");
    assert!(drawn.contains("What the button does."), "{drawn}");
}

/// Another version started while this one is open is said at once, before what waited already
/// (#270); closed, that is shown again.
#[test]
fn another_version_started_is_said_first() {
    let mut w = Window::open(tempfile::tempdir().unwrap().path(), OPTIONS);
    w.app.prefs.bar.put(crate::notice::Notice {
        about: crate::notice::About::Found,
        text: "Something older.".into(),
        hint: None,
        act: None,
    });
    w.app.say_other_version("Another one was started.".into());
    let drawn = w.drawn();
    assert!(drawn.contains("Another one was started."), "{drawn}");
    assert!(!drawn.contains("Something older."), "{drawn}");
    w.click_on(button_id("Close"));
    let drawn = w.drawn();
    assert!(!drawn.contains("Another one was started."), "{drawn}");
    assert!(drawn.contains("Something older."), "{drawn}");
}

// ---- Custom Clean's ticks (#19) ----

const CUSTOM: Asked = (Some("custom"), None);

/// The place of row `row` of the list: a heading's icon, or an item's check box.
fn tick_box(row: usize, heading: bool) -> Pos2 {
    let x = if heading { 121.0 } else { 141.0 };
    pos2(x, 102.0 + 18.0 * row as f32 + 9.0)
}

/// Microsoft Edge's rows on the Windows tab, the first: its heading, then nine items, of which
/// the first starts ticked. Of the others only Session can be ticked in this version.
const EDGE: std::ops::Range<usize> = 1..10;
const EDGE_SESSION: usize = 6;

fn ticked(w: &Window) -> Vec<usize> {
    let (_, on) = w.app.state.custom.rows(crate::cleaning::Tab::Windows);
    (0..on.len()).filter(|i| on[*i]).collect()
}

/// A saved tick: `on:` and the entry's mark.
fn is_on(word: &serde_json::Value) -> bool {
    let mark = word.as_str().and_then(|word| word.strip_prefix("on:"));
    mark.is_some_and(|m| m.len() == 16 && m.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A click on a box is saved, and only what differs from how the boxes start; the next start has
/// it; the way back leaves nothing in the file.
#[test]
fn a_clicked_box_is_as_it_was_left_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), CUSTOM);
    let first = ticked(&w);
    assert!(
        first.contains(&1) && !first.contains(&EDGE_SESSION),
        "{first:?}"
    );
    w.click(tick_box(1, false));
    w.click(tick_box(EDGE_SESSION, false));
    let now = ticked(&w);
    assert!(!now.contains(&1) && now.contains(&EDGE_SESSION), "{now:?}");
    // Saved at the click: the window is still open, and may never be closed.
    w.app.prefs.settled();
    let list = saved(dir.path())["custom_ticks"].clone();
    assert_eq!(list.as_object().unwrap().len(), 2, "{list}");
    assert_eq!(list["mcl/edge/internet-cache"], "off");
    assert!(is_on(&list["mcl/edge/session"]), "{list}");
    w.close();

    let mut w = Window::open(dir.path(), CUSTOM);
    assert_eq!(ticked(&w), now);
    w.click(tick_box(1, false));
    w.click(tick_box(EDGE_SESSION, false));
    w.close();
    assert_eq!(saved(dir.path())["custom_ticks"], serde_json::json!({}));
    assert_eq!(ticked(&Window::open(dir.path(), CUSTOM)), first);
}

/// A heading's icon, and Space on a selection, save each entry they tick; what can't be ticked stays out.
#[test]
fn a_ticked_group_is_saved_entry_by_entry() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), CUSTOM);
    w.click(tick_box(0, true));
    let edge = |w: &Window| ticked(w).iter().filter(|i| EDGE.contains(i)).count();
    assert_eq!(edge(&w), 2);
    w.close();
    let list = saved(dir.path())["custom_ticks"].clone();
    // All but the one that starts ticked.
    assert_eq!(list.as_object().unwrap().len(), 1, "{list}");
    assert!(is_on(&list["mcl/edge/session"]), "{list}");

    // Open again, all that can be are ticked: the icon unticks them all.
    let mut w = Window::open(dir.path(), CUSTOM);
    assert_eq!(edge(&w), 2);
    w.click(tick_box(0, true));
    w.close();
    let only = serde_json::json!({ "mcl/edge/internet-cache": "off" });
    assert_eq!(saved(dir.path())["custom_ticks"], only);

    // The name selects, Space ticks.
    let mut w = Window::open(dir.path(), CUSTOM);
    assert_eq!(edge(&w), 0);
    w.click(pos2(170.0, tick_box(EDGE_SESSION, false).y));
    w.press(Key::Space);
    w.close();
    let list = saved(dir.path())["custom_ticks"].clone();
    assert!(is_on(&list["mcl/edge/session"]), "{list}");
}

/// A list no Mister Cleaner wrote ticks nothing, keeps the window going, and stays in the file
/// when a box is clicked.
#[test]
fn a_strange_list_ticks_nothing_and_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let list = serde_json::json!({
        "mcl/edge/cookies": true, "mcl/edge/session": ["on:0123456789abcdef"], "MCL/EDGE/COOKIES": "on:0123456789abcdef",
        "bleachbit/microsoft_edge/cookies": "on:0123456789abcdef", "winapp2/Of Later": "on:0123456789abcdef",
        "\u{0}\u{7}": "on:0123456789abcdef", "": "on:0123456789abcdef", "mcl/edge/internet-history": "loses",
    });
    let json = serde_json::json!({ "version": 1, "custom_ticks": list });
    std::fs::write(file(dir.path()), json.to_string()).unwrap();
    let mut w = Window::open(dir.path(), CUSTOM);
    let untouched = tempfile::tempdir().unwrap();
    assert_eq!(
        ticked(&w),
        ticked(&Window::open(untouched.path(), CUSTOM)),
        "the defaults"
    );
    w.click(tick_box(1, false));
    w.close();
    let mut wanted = list;
    wanted["mcl/edge/internet-cache"] = "off".into();
    assert_eq!(saved(dir.path())["custom_ticks"], wanted);
}

/// A tick that can't be saved is said by the bar, and is there all the same.
#[test]
fn a_tick_that_cant_be_saved_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    // A file where the data folder should be: every save fails.
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut w = Window::open(&dir, CUSTOM);
    w.click(tick_box(EDGE_SESSION, false));
    w.until("said", |d| d.contains("couldn't be saved"));
    assert!(ticked(&w).contains(&EDGE_SESSION));
}

/// What the bar has to say, all of it.
fn said(w: &Window) -> String {
    let texts: Vec<&str> = w
        .app
        .prefs
        .bar
        .waiting()
        .iter()
        .map(|n| n.text.as_str())
        .collect();
    texts.join(" | ")
}

/// Close what the bar says, so that the page is at its measured place.
fn close_bar(w: &mut Window) {
    while !w.app.prefs.bar.waiting().is_empty() {
        w.click_on(button_id("Close"));
    }
}

/// A damaged or missing file takes an earlier copy, which has ticks the person has taken away
/// since: they don't come back, now or at the next start, and the bar says so. What was unticked
/// stays unticked.
#[test]
fn a_tick_taken_away_does_not_come_back_with_an_earlier_copy() {
    type Damage = fn(&Path);
    let ways: [(&str, Damage); 3] = [
        ("only zeros", |p| {
            let len = std::fs::metadata(p).unwrap().len() as usize;
            std::fs::write(p, vec![0; len]).unwrap();
        }),
        ("cut short", |p| {
            let bytes = std::fs::read(p).unwrap();
            std::fs::write(p, &bytes[..bytes.len() / 2]).unwrap();
        }),
        ("missing", |p| std::fs::remove_file(p).unwrap()),
    ];
    for (way, damage) in ways {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Window::open(dir.path(), CUSTOM);
        w.click(tick_box(1, false));
        w.app.prefs.settled();
        w.click(tick_box(EDGE_SESSION, false));
        w.close();
        let mut w = Window::open(dir.path(), CUSTOM);
        assert!(ticked(&w).contains(&EDGE_SESSION));
        w.click(tick_box(EDGE_SESSION, false));
        w.close();
        let mut backup = file(dir.path()).into_os_string();
        backup.push(".bak");
        let backup = std::fs::read_to_string(backup).unwrap();
        assert!(backup.contains("mcl/edge/session"), "{backup}");

        damage(&file(dir.path()));
        for start in ["first", "second"] {
            let w = Window::open(dir.path(), CUSTOM);
            let on = ticked(&w);
            assert!(
                !on.contains(&EDGE_SESSION),
                "{way}, {start} start: the tick is back"
            );
            assert!(!on.contains(&1), "{way}, {start} start: the untick is lost");
            // At once, not under another message.
            let first = w.app.prefs.bar.waiting().first().map(|n| n.text.clone());
            let told = first.is_some_and(|text| text.contains("have to be set again"));
            assert_eq!(told, start == "first", "{way}, {start} start: {}", said(&w));
            w.close();
        }
    }
}

/// A value that is there but means nothing here: not ticked, also where the box starts ticked.
#[test]
fn a_word_not_understood_is_no_tick() {
    let words = ["\"of later\"", "true", "null", "\"\"", "\"ON\"", "{}"];
    for word in words {
        let dir = tempfile::tempdir().unwrap();
        let json = format!(
            r#"{{ "version": 1, "custom_ticks": {{ "mcl/edge/internet-cache": {word} }} }}"#
        );
        std::fs::write(file(dir.path()), json).unwrap();
        let w = Window::open(dir.path(), CUSTOM);
        assert!(!ticked(&w).contains(&1), "{word}");
    }
}

/// A list longer than ours can be isn't used, and not lost either: a click doesn't put a short
/// one in its place, and the bar says why ticks aren't kept.
#[test]
fn a_list_too_long_is_said_and_stays_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let list: serde_json::Map<String, serde_json::Value> = (0..=mcl_settings::MOST_TICKS)
        .map(|i| (format!("winapp2/{i}"), "off".into()))
        .collect();
    let json = serde_json::json!({ "version": 1, "theme": "dark", "custom_ticks": list });
    std::fs::write(file(dir.path()), json.to_string()).unwrap();
    let mut w = Window::open(dir.path(), CUSTOM);
    assert!(said(&w).contains("couldn't be used"), "{}", said(&w));
    close_bar(&mut w);
    w.click(tick_box(EDGE_SESSION, false));
    assert!(ticked(&w).contains(&EDGE_SESSION), "in this run");
    // Something else is saved all the same.
    w.app.select(Section::Registry, None);
    w.frame(vec![]);
    w.close();
    let after = saved(dir.path());
    assert_eq!(after["custom_ticks"], json["custom_ticks"]);
    assert_eq!(after["last_section"], "registry");
    assert_eq!(after["theme"], "dark");
}

/// Ticks that are no list cost nothing else: the other settings are read, no earlier copy with
/// other ticks is taken, and the next click starts a list.
#[test]
fn ticks_that_are_no_list_cost_only_the_ticks() {
    for ticks in ["null", "true", "7", r#"["mcl/edge/session"]"#, r#""on""#] {
        let dir = tempfile::tempdir().unwrap();
        let json = format!(r#"{{ "version": 1, "theme": "dark", "custom_ticks": {ticks} }}"#);
        std::fs::write(file(dir.path()), json).unwrap();
        let mut backup = file(dir.path()).into_os_string();
        backup.push(".bak");
        let old = r#"{ "version": 1, "theme": "light", "custom_ticks": { "mcl/edge/session": "loses" } }"#;
        std::fs::write(backup, old).unwrap();

        let mut w = Window::open(dir.path(), CUSTOM);
        assert_eq!(w.app.prefs.theme(), Some(Choice::Dark), "{ticks}");
        assert!(!ticked(&w).contains(&EDGE_SESSION), "{ticks}");
        assert!(
            said(&w).contains("have to be set again"),
            "{ticks}: {}",
            said(&w)
        );
        close_bar(&mut w);
        w.click(tick_box(EDGE_SESSION, false));
        w.close();
        assert!(
            ticked(&Window::open(dir.path(), CUSTOM)).contains(&EDGE_SESSION),
            "{ticks}"
        );
    }
}

/// Every page that isn't built yet says so, for a person who meets the app for the first time; the
/// first page a new copy shows is one of them.
#[test]
fn a_page_that_isnt_built_yet_says_so() {
    let built = ["startup", "uninstall", "apps", "settings", "about"];
    let dir = tempfile::tempdir().unwrap();
    let mut pages = vec!["health".to_owned()];
    for s in [Section::Tools, Section::Debloat, Section::Options] {
        let unbuilt = s.pages().iter().filter(|p| !built.contains(&p.id));
        pages.extend(unbuilt.map(|p| format!("{}/{}", s.id(), p.id)));
    }
    assert_eq!(pages.len(), 1 + 6 + 12 + 9);
    for page in pages {
        let drawn = Window::open(dir.path(), (Some(&page), None)).drawn();
        assert!(drawn.contains(NOT_BUILT), "{page}: {drawn}");
        assert!(drawn.contains("Here you will "), "{page}: {drawn}");
    }
}

/// Health Check's Start does nothing yet: it is off, also for the Tab key and screen readers.
#[test]
fn health_checks_start_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), (Some("health"), None));
    w.ctx.enable_accesskit();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(m::CLIENT_W, m::CLIENT_H));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let out = w.ctx.run_ui(input, |ui| w.app.window(ui));
    let nodes = out
        .platform_output
        .accesskit_update
        .expect("asked for")
        .nodes;
    let start: Vec<_> = nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Start"))
        .collect();
    let [(_, start)] = start[..] else {
        panic!("one Start: {start:?}");
    };
    assert!(start.is_disabled());
}

/// Registry looks but fixes nothing yet: its scan can be started, and its fix is drawn off.
#[test]
fn the_registry_fix_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Window::open(dir.path(), (Some("registry"), None));
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(m::CLIENT_W, m::CLIENT_H));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    text::take_drawn();
    w.ctx
        .run_ui(input, |ui| w.app.window(ui))
        .textures_delta
        .clear();
    let drawn = text::take_drawn();
    for (label, off) in [("Scan for Issues", false), ("Fix selected Issues...", true)] {
        let button = drawn.iter().find(|d| d.text == label).expect(label);
        let is_off = button.fg == crate::theme::get().action_off_text;
        assert_eq!(is_off, off, "{label}");
    }
}

/// About says which version this is, and where its source is.
#[test]
fn about_names_the_version_the_licence_and_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let drawn = Window::open(dir.path(), (Some("options/about"), None)).drawn();
    for part in [
        format!("Mister Cleaner {}", version_line()),
        "GNU General Public License, version 3 or later".to_owned(),
        "https://github.com/anefzaoui/mistercleaner".to_owned(),
    ] {
        assert!(drawn.contains(&part), "{part}: {drawn}");
    }
}
