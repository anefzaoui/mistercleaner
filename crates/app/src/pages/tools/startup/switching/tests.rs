//! The switch from the button to the undo, over the change engine's made-up Windows.

use std::sync::Mutex;

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{ErrorKind, RegKey, RegRoot, RegValue, SysError};

use super::*;
use crate::tools::fake::FakePc;
use crate::tools::startup::switch::look;
use crate::tools::startup::{Place, entries};
use crate::tools::{Data, Hive};

const NOW: Option<(u32, u32)> = Some((10, 0));
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn record() -> RegKey {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    RegKey::new(RegRoot::CurrentUser, key)
}

/// Two entries of the account, one that runs once, one of the computer.
fn listed() -> Vec<Entry> {
    let pc = FakePc::new()
        .text(Hive::Account, RUN, "Chat", "a.exe")
        .text(Hive::Account, RUN, "Notes", "b.exe")
        .text(Hive::Account, &format!("{RUN}Once"), "Once", "c.exe")
        .text(Hive::Machine, RUN, "Sound", "d.exe");
    entries(&pc).entries
}

fn named<'a>(all: &'a [Entry], names: &[&str]) -> Vec<&'a Entry> {
    names
        .iter()
        .map(|n| all.iter().find(|e| e.name == *n).expect(n))
        .collect()
}

/// The account's entries on a made-up PC: names and commands, which a test changes under way.
#[derive(Clone)]
pub struct Entries(Arc<Mutex<Vec<(String, String)>>>);

impl Entries {
    pub fn of(all: &[(&str, &str)]) -> Entries {
        let owned = all.iter().map(|(n, c)| (n.to_string(), c.to_string()));
        Entries(Arc::new(Mutex::new(owned.collect())))
    }

    /// `name` starts `command` from now on; none: it is gone.
    fn becomes(&self, name: &str, command: Option<&str>) {
        let mut all = self.0.lock().unwrap();
        all.retain(|(n, _)| n != name);
        all.extend(command.map(|c| (name.to_string(), c.to_string())));
    }

    /// What a change is about, with the records of `system`.
    pub fn watch(&self, system: &FakeSystem) -> Watch {
        let (mine, system) = (self.clone(), system.clone());
        Arc::new(move |change| {
            let mut pc = FakePc::new();
            for (name, command) in mine.0.lock().unwrap().iter() {
                pc = pc.text(Hive::Account, RUN, name, command);
                if let Some(v) = system.value(&record(), name) {
                    pc = pc.value(Hive::Account, &record().path, name, Data::Bytes(v.data));
                }
            }
            look(&pc, change)
        })
    }
}

struct Page {
    mine: Entries,
    ctx: Context,
    system: FakeSystem,
    dir: tempfile::TempDir,
    switching: Switching,
}

impl Page {
    fn new() -> Page {
        let (system, dir) = (FakeSystem::new(), tempfile::tempdir().unwrap());
        let (s, d) = (system.clone(), dir.path().to_path_buf());
        let open = move |_: &Context| crate::own_changes::made_up(&d, s.clone());
        let mine = Entries::of(&[("Chat", "a.exe"), ("Notes", "b.exe")]);
        let watch = mine.watch(&system);
        Page {
            ctx: Context::default(),
            system,
            dir,
            switching: Switching::with(Box::new(open), watch),
            mine,
        }
    }

    /// Frames until `there`; whether the list was to be read again.
    fn until(&mut self, there: impl Fn(&Switching) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(60);
        let mut again = false;
        loop {
            again |= self.switching.update(&self.ctx);
            if there(&self.switching) {
                return again;
            }
            assert!(
                Instant::now() < end,
                "it didn't come: {:?}",
                self.switching.said()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn press(&mut self, names: &[&str], on: bool) {
        let all = listed();
        self.switching
            .press(&self.ctx, &named(&all, names), on, NOW);
    }

    /// Undo, up to its question.
    fn asks_back(&mut self) -> Vec<String> {
        self.switching.press_undo(&self.ctx);
        self.until(|s| s.shows_a_question() || s.idle());
        let asking = self.switching.asking();
        asking.map(|a| a.lines.clone()).unwrap_or_default()
    }

    /// Yes, and what came of it. The list is read again after every one.
    fn yes(&mut self) -> String {
        self.switching.answer(true);
        assert!(self.until(Switching::idle), "the list is read again");
        self.switching.said().unwrap_or_default().to_string()
    }

    fn first_byte(&self, name: &str) -> Option<u8> {
        self.system.value(&record(), name).map(|v| v.data[0])
    }
}

#[test]
fn it_asks_then_switches_off_and_undo_puts_the_old_record_back() {
    let mut p = Page::new();
    let old = RegValue {
        kind: RegValue::BINARY,
        data: vec![6, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
    };
    p.system.put_value(&record(), "Chat", old.clone());
    p.press(&["Chat", "Notes", "Sound"], false);
    p.until(Switching::shows_a_question);
    let asking = p.switching.asking().unwrap();
    assert_eq!(asking.button(), "Switch off");
    let expected = [
        "Chat: switched off. Starts each time this account signs in (HKCU:Run): a.exe".to_string(),
        "Notes: switched off. Starts each time this account signs in (HKCU:Run): b.exe".into(),
        "These stay as they are:".into(),
        format!("Sound: {COMPUTERS}"),
        KEPT.into(),
    ];
    assert_eq!(asking.lines, expected);
    // Nothing is written before the answer.
    assert_eq!(p.system.value(&record(), "Chat"), Some(old.clone()));
    p.switching.answer(true);
    assert!(p.until(Switching::idle), "the list is read again");
    assert_eq!(p.switching.said(), Some("2 entries are switched off."));
    assert_eq!(
        (p.first_byte("Chat"), p.first_byte("Notes")),
        (Some(3), Some(3))
    );
    assert_eq!(p.switching.undoable(), Some("switch off 2 entries"));
    let asked = p.asks_back();
    assert_eq!(
        asked[0],
        "Chat: switched on again. Starts each time this account signs in (HKCU:Run): a.exe"
    );
    assert_eq!(p.first_byte("Chat"), Some(3), "not before the yes");
    assert_eq!(p.yes(), "Undone: 2 entries are as they were.");
    assert_eq!(p.system.value(&record(), "Chat"), Some(old));
    assert_eq!(p.system.value(&record(), "Notes"), None);
    assert_eq!(p.switching.undoable(), None);
}

/// Two entries of one name are told apart by where they are and what they start.
#[test]
fn the_question_shows_the_place_and_the_command() {
    let of = |command: &str| said_about(Place::AccountFolder, command);
    assert_eq!(
        of(r"C:\Start\Chat.lnk"),
        r"In this account's Startup folder (Startup User): C:\Start\Chat.lnk"
    );
    let long = of(&"é".repeat(600));
    assert!(long.ends_with("é…") && long.chars().count() < 600, "{long}");
}

#[test]
fn a_no_changes_nothing() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.switching.answer(false);
    assert!(!p.until(Switching::idle));
    assert_eq!((p.first_byte("Chat"), p.switching.said()), (None, None));
    assert_eq!(p.switching.undoable(), None);
}

/// Something else switched the entry between the question and the answer.
#[test]
fn an_entry_that_changed_meanwhile_is_left_and_said() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    let theirs = RegValue {
        kind: RegValue::BINARY,
        data: vec![3; 12],
    };
    p.system.put_value(&record(), "Chat", theirs.clone());
    p.switching.answer(true);
    p.until(Switching::idle);
    let said = p.switching.said().unwrap();
    assert!(
        said.starts_with("Nothing was changed. Chat was changed"),
        "{said}"
    );
    assert_eq!(p.system.value(&record(), "Chat"), Some(theirs));
}

#[test]
fn a_button_that_is_off_says_why() {
    let all = listed();
    let page = Page::new();
    let s = &page.switching;
    let why = |names: &[&str], on, windows| s.off(&named(&all, names), on, windows);
    assert_eq!(why(&[], false, NOW).as_deref(), Some(NOTHING_SELECTED));
    assert_eq!(why(&["Chat"], false, NOW), None);
    assert_eq!(why(&["Chat", "Sound"], false, NOW), None, "one of them can");
    assert_eq!(why(&["Sound"], false, NOW).as_deref(), Some(COMPUTERS));
    for (name, on, windows, part) in [
        ("Chat", true, NOW, "already"),
        ("Once", false, NOW, "runs once"),
        ("Chat", false, Some((6, 1)), "Windows 7"),
        // It may be Windows 7: nothing is written on a guess.
        ("Chat", false, None, "which Windows this is"),
    ] {
        let said = why(&[name], on, windows).unwrap();
        assert!(said.contains(part), "{said}");
        assert!(!said.starts_with(name), "{said}");
    }
}

/// While another page has the session, it is asked for again, and the order isn't lost.
#[test]
fn it_waits_for_another_page_and_goes_on() {
    use std::cell::Cell;
    use std::rc::Rc;
    let mut p = Page::new();
    let (system, dir) = (p.system.clone(), p.dir.path().to_path_buf());
    let busy = Rc::new(Cell::new(true));
    let is = busy.clone();
    let watch = p.mine.watch(&p.system);
    let open = move |_: &Context| {
        if is.get() {
            return Err(Refused::Busy);
        }
        crate::own_changes::made_up(&dir, system.clone())
    };
    p.switching = Switching::with(Box::new(open), watch);
    p.press(&["Chat"], false);
    assert_eq!(p.switching.said(), Some(BUSY));
    assert!(!p.switching.idle());
    busy.set(false);
    p.until(Switching::shows_a_question);
    p.switching.answer(false);
}

/// The page is done with its session before that has ended: here its thread is held back, as a slow PC
/// may do. Nobody else gets in until it is gone, and an order of that moment waits for it.
#[test]
fn an_idle_page_may_still_have_its_session() {
    use std::sync::mpsc;
    let mut p = Page::new();
    let (system, dir) = (p.system.clone(), p.dir.path().to_path_buf());
    let (go, wait) = mpsc::channel::<()>();
    let wait = Arc::new(Mutex::new(wait));
    let open = move |_: &Context| {
        let wait = wait.clone();
        // Once `go` is dropped nothing is held back any more.
        let held = move || _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(60));
        own_changes::made_up_waking(&dir, system.clone(), held)
    };
    p.switching = Switching::with(Box::new(open), p.mine.watch(&p.system));
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let next = own_changes::made_up(p.dir.path(), p.system.clone());
    assert_eq!(next.err(), Some(Refused::Busy));
    p.press(&["Chat"], false);
    assert_eq!(p.switching.said(), Some(BUSY));
    drop(go);
    p.until(Switching::shows_a_question);
    assert_eq!(p.yes(), "Chat is switched off.");
    own_changes::let_go(p.dir.path());
    assert!(own_changes::made_up(p.dir.path(), p.system.clone()).is_ok());
}

/// Stopped in the middle of a switch: the page looks up what stands and says so, and what was done
/// can be undone.
#[test]
fn a_switch_that_was_cut_is_said_and_can_be_undone() {
    let mut p = Page::new();
    p.press(&["Chat", "Notes"], false);
    p.until(Switching::shows_a_question);
    p.system.crash_after(0);
    p.switching.answer(true);
    p.until(Switching::idle);
    let cut = format!("{CUT} What it had already switched can be undone.");
    assert_eq!(p.switching.said(), Some(&*cut));
    assert_eq!(p.switching.undoable(), Some("switch off 2 entries"));
    assert_eq!(
        (p.first_byte("Chat"), p.first_byte("Notes")),
        (Some(3), None)
    );
    assert_eq!(p.asks_back().len(), 2);
    p.yes();
    assert_eq!(p.first_byte("Chat"), None);
}

/// Stopped before the first record was written, or something else wrote it just then: Undo is off,
/// so nothing is said to be undoable.
#[test]
fn a_cut_switch_that_wrote_nothing_offers_no_undo() {
    for foreign in [false, true] {
        let mut p = Page::new();
        p.press(&["Chat"], false);
        p.until(Switching::shows_a_question);
        if foreign {
            p.system.before_op(Op::SetValue, 0, |w| {
                w.put_value(&record(), "Chat", off_by_another());
            });
        }
        p.system.crash_before(Op::SetValue);
        p.switching.answer(true);
        p.until(Switching::idle);
        let said = p.switching.said().unwrap().to_string();
        assert!(said.starts_with(CUT), "{said}");
        assert!(!said.contains("can be undone"), "{said}");
        assert_eq!(said.contains("Nothing was switched."), !foreign, "{said}");
        assert_eq!(said.contains("look at the list"), foreign, "{said}");
        assert_eq!(p.switching.undoable(), None);
        assert_eq!(p.switching.no_undo(), Some(NO_SWITCH));
    }
}

/// What can be undone can't be looked up: Undo says why, and not that there is nothing. The page's
/// next reading asks again.
#[test]
fn undo_says_why_it_isnt_known_what_can_be_undone() {
    let mut p = Page::new();
    // Another Mister Cleaner has the journal.
    let act = Act::SwitchStartup;
    let other = own_changes::door::tried(act, p.dir.path(), p.system.clone());
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let why = p.switching.no_undo().unwrap();
    assert!(why.contains("Another Mister Cleaner"), "{why}");
    assert_eq!(p.switching.unclear(), Some(why));
    assert_eq!(p.switching.said(), None, "nobody asked");
    drop(other);
    p.switching.look_again(&p.ctx);
    p.until(Switching::idle);
    assert_eq!(p.switching.no_undo(), Some(NO_SWITCH));
    assert_eq!(p.switching.unclear(), None);

    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    assert_eq!(p.switching.no_undo(), None);
    let opened_again = |p: &mut Page| {
        let (system, dir) = (p.system.clone(), p.dir.path().to_path_buf());
        let open = move |_: &Context| crate::own_changes::made_up(&dir, system.clone());
        p.switching = Switching::with(Box::new(open), p.mine.watch(&p.system));
        p.switching.look(&p.ctx);
        p.until(Switching::idle);
    };
    // Its journal is damaged.
    own_changes::let_go(p.dir.path());
    let journal = p.dir.path().join("changes").join("journal.jsonl");
    let whole = std::fs::read_to_string(&journal).unwrap();
    let (first, rest) = whole.split_once('\n').unwrap();
    let damaged = format!("{first}\nnot a line of it\n{rest}");
    std::fs::write(&journal, &damaged).unwrap();
    opened_again(&mut p);
    let why = p.switching.no_undo().unwrap();
    assert!(why.contains("is damaged"), "{why}");
    // Started as administrator: told by the engine, or known before.
    p.system.raise();
    opened_again(&mut p);
    assert_eq!(p.switching.no_undo(), Some(RAISED));
    p.switching.closed = Some(shut(Closed::Raised));
    assert_eq!(p.switching.no_undo(), Some(RAISED));
}

/// What was switched before Mister Cleaner was started again can still be undone.
#[test]
fn the_last_switch_is_found_when_the_page_opens() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.switching.answer(true);
    p.until(Switching::idle);
    let (system, dir) = (p.system.clone(), p.dir.path().to_path_buf());
    let watch = p.mine.watch(&p.system);
    let open = move |_: &Context| crate::own_changes::made_up(&dir, system.clone());
    p.switching = Switching::with(Box::new(open), watch);
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    assert_eq!(p.switching.said(), None);
    assert_eq!(p.asks_back().len(), 2);
    p.yes();
    assert_eq!(p.first_byte("Chat"), None);
}

/// The entry isn't the one of the list any more, or can't be told: it isn't even asked about, and
/// the others are.
#[test]
fn an_entry_that_changed_since_the_list_isnt_asked_about() {
    let mut p = Page::new();
    p.mine.becomes("Chat", Some("evil.exe"));
    p.press(&["Chat", "Notes"], false);
    assert!(
        p.until(Switching::shows_a_question),
        "the list is read again"
    );
    let lines = &p.switching.asking().unwrap().lines;
    assert!(lines[0].starts_with("Notes: switched off."), "{lines:?}");
    assert_eq!(lines[2], format!("Chat: {CHANGED}"));
    assert_eq!(p.yes(), "Notes is switched off.");
    assert_eq!(p.first_byte("Chat"), None);
    for now in [Some("evil.exe"), None] {
        let mut p = Page::new();
        p.mine.becomes("Chat", now);
        p.press(&["Chat"], false);
        assert!(p.until(Switching::idle), "the list is read again");
        assert_eq!(p.switching.said(), Some(&*format!("Chat: {CHANGED}")));
        assert_eq!(p.first_byte("Chat"), None);
    }
}

/// It becomes another one while the question is open: nothing at all is written.
#[test]
fn an_entry_that_changes_during_the_question_stops_the_switch() {
    for now in [Some("evil.exe"), None] {
        let mut p = Page::new();
        p.press(&["Chat", "Notes"], false);
        p.until(Switching::shows_a_question);
        p.mine.becomes("Notes", now);
        assert_eq!(p.yes(), format!("{STALE} It is about: Notes."));
        assert_eq!((p.first_byte("Chat"), p.first_byte("Notes")), (None, None));
        assert_eq!(p.switching.undoable(), None);
    }
}

/// It becomes another one between the last look and the write, for off and for on: that one switch
/// is taken back at once, the other stands.
#[test]
fn a_switch_that_hit_another_entry_is_taken_back() {
    for on in [false, true] {
        let mut p = Page::new();
        let old = (on).then(|| RegValue {
            kind: RegValue::BINARY,
            data: vec![7, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
        });
        for name in ["Chat", "Notes"] {
            if let Some(v) = &old {
                p.system.put_value(&record(), name, v.clone());
            }
        }
        let mut all = listed();
        for e in &mut all {
            e.on = Some(!on);
        }
        let chosen = named(&all, &["Chat", "Notes"]);
        p.switching.press(&p.ctx, &chosen, on, NOW);
        p.until(Switching::shows_a_question);
        let mine = p.mine.clone();
        p.system.before_op(Op::SetValue, 0, move |_| {
            mine.becomes("Chat", Some("evil.exe"));
        });
        let state = if on { "on" } else { "off" };
        assert_eq!(
            p.yes(),
            format!(
                "Notes is switched {state}. Chat became another entry at that very moment, so its switch was taken back."
            )
        );
        assert_eq!(p.system.value(&record(), "Chat"), old, "as it was");
        assert_eq!(p.first_byte("Notes"), Some(if on { 2 } else { 3 }));
    }
}

/// A watch that can't read what an entry starts from the next `op` on.
fn unread_from(p: &Page, op: Op) -> Watch {
    let (sees, blind) = (p.switching.watch.clone(), Arc::new(Mutex::new(false)));
    let now = blind.clone();
    p.system
        .before_op(op, 0, move |_| *now.lock().unwrap() = true);
    Arc::new(move |change| match *blind.lock().unwrap() {
        true => Now::Unread,
        false => sees(change),
    })
}

/// An entry that only couldn't be read isn't said to have become another one: not right after its
/// switch, not at the yes, and not at its undo.
#[test]
fn an_entry_that_cant_be_read_isnt_called_another() {
    let mut p = Page::new();
    let sees = p.switching.watch.clone();
    p.switching.watch = unread_from(&p, Op::SetValue);
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    assert_eq!(
        p.yes(),
        "Chat couldn't be read whole right after its switch, so its switch was taken back."
    );
    assert_eq!(p.first_byte("Chat"), None);
    // At the yes.
    p.switching.watch = sees.clone();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.switching.watch = Arc::new(|_| Now::Unread);
    assert_eq!(p.yes(), format!("Nothing was changed. Chat: {UNREAD_NOW}"));
    assert_eq!(p.first_byte("Chat"), None);
    // At the undo's yes, and right after the undo.
    p.switching.watch = sees.clone();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    p.asks_back();
    p.switching.watch = Arc::new(|_| Now::Unread);
    assert_eq!(p.yes(), format!("Chat: {UNREAD_BACK}"));
    assert_eq!(p.first_byte("Chat"), Some(3));
    p.switching.watch = sees;
    p.switching.watch = unread_from(&p, Op::DeleteValue);
    p.asks_back();
    let said = p.yes();
    assert!(
        said.contains("couldn't be read whole right after"),
        "{said}"
    );
    assert_eq!(p.first_byte("Chat"), None);
}

/// The same, and the record was changed too by then: it can't be taken back, and that is said.
#[test]
fn a_switch_that_cant_be_taken_back_is_said() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    let mine = p.mine.clone();
    let theirs = RegValue {
        kind: RegValue::BINARY,
        data: vec![5; 12],
    };
    let new = theirs.clone();
    p.system.after_op(Op::SetValue, 0, move |s| {
        mine.becomes("Chat", Some("evil.exe"));
        s.put_value(&record(), "Chat", new);
    });
    p.switching.answer(true);
    p.until(Switching::idle);
    let said = p.switching.said().unwrap();
    assert!(said.contains("Chat"), "{said}");
    assert!(!said.contains("is switched off"), "{said}");
    assert_eq!(p.system.value(&record(), "Chat"), Some(theirs));
}

/// Windows shows something else than what was asked for: it isn't said to be switched.
#[test]
fn what_windows_doesnt_show_isnt_said() {
    let mut p = Page::new();
    let (watch, blind) = (p.mine.watch(&p.system), p.mine.watch(&FakeSystem::new()));
    p.switching.watch = blind;
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    let said = p.yes();
    assert!(said.contains("doesn't say switched off"), "{said}");
    assert!(!said.contains("is switched"), "{said}");
    p.switching.watch = watch;
    p.asks_back();
    assert_eq!(p.yes(), "Undone: the entry is as it was.");
}

/// Days later another command has the name: the question shows that one; it is undone only if it
/// is still that one after the yes.
#[test]
fn an_undo_shows_what_the_entry_starts_now() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    p.mine.becomes("Chat", Some("other.exe"));
    let (system, dir) = (p.system.clone(), p.dir.path().to_path_buf());
    let open = move |_: &Context| crate::own_changes::made_up(&dir, system.clone());
    p.switching = Switching::with(Box::new(open), p.mine.watch(&p.system));
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let asked = p.asks_back();
    assert!(asked[0].ends_with("(HKCU:Run): other.exe"), "{asked:?}");
    p.mine.becomes("Chat", Some("evil.exe"));
    let said = p.yes();
    assert!(said.contains("so it isn't undone"), "{said}");
    assert_eq!(p.first_byte("Chat"), Some(3));
    // Between the look and the undo: it can only be said.
    p.asks_back();
    let mine = p.mine.clone();
    p.system.before_op(Op::DeleteValue, 0, move |_| {
        mine.becomes("Chat", Some("worse.exe"));
    });
    let said = p.yes();
    assert!(
        said.contains("became another entry while it was undone"),
        "{said}"
    );
    assert!(said.contains("(HKCU:Run): worse.exe. To stop it"), "{said}");
}

/// What it starts can't be read now: it stays as it is, that is said, and the undo stays there for
/// later.
#[test]
fn an_undo_that_cant_look_waits_for_later() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    let watch = std::mem::replace(&mut p.switching.watch, Arc::new(|_| Now::Unread));
    assert!(p.asks_back().is_empty(), "no question");
    assert_eq!(p.switching.said(), Some(&*format!("Chat: {UNREAD_BACK}")));
    assert_eq!(p.first_byte("Chat"), Some(3));
    p.switching.watch = watch;
    p.asks_back();
    assert_eq!(p.yes(), "Undone: the entry is as it was.");
}

/// An entry that is gone gets its old record back, which starts nothing.
#[test]
fn an_undo_for_an_entry_that_is_gone_is_fine() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    p.mine.becomes("Chat", None);
    let asked = p.asks_back();
    assert!(
        asked[0].starts_with("Chat: this entry is gone."),
        "{asked:?}"
    );
    assert_eq!(
        p.yes(),
        "Chat: undone. The entry itself is gone, so nothing starts."
    );
    assert_eq!(p.first_byte("Chat"), None);
}

/// The list is older than a switch made elsewhere: what is that way already isn't written again.
#[test]
fn an_entry_switched_elsewhere_since_the_list_stays() {
    let mut p = Page::new();
    let theirs = RegValue {
        kind: RegValue::BINARY,
        data: vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
    };
    p.system.put_value(&record(), "Chat", theirs.clone());
    p.press(&["Chat"], false);
    assert!(
        p.until(|s| s.idle() || s.shows_a_question()),
        "the list is read again"
    );
    assert_eq!(
        p.switching.said(),
        Some(&*format!("Chat: {}", Cant::Already.why()))
    );
    assert_eq!(p.system.value(&record(), "Chat"), Some(theirs));
    // Beside another one it is among those that stay.
    p.press(&["Chat", "Notes"], false);
    p.until(Switching::shows_a_question);
    let lines = &p.switching.asking().unwrap().lines;
    assert!(lines[0].starts_with("Notes: switched off."), "{lines:?}");
    assert_eq!(lines[2], format!("Chat: {}", Cant::Already.why()));
}

/// The last switch was changed elsewhere since: it stays, and the ones before it can still be
/// undone, but for an older one of the same entry.
#[test]
fn a_switch_changed_elsewhere_doesnt_block_the_older_ones() {
    let mut p = Page::new();
    for name in ["Chat", "Notes"] {
        p.press(&[name], false);
        p.until(Switching::shows_a_question);
        p.yes();
    }
    // Notes, on again by Mister Cleaner too, and then off by something else.
    let mut all = listed();
    all.iter_mut().for_each(|e| e.on = Some(false));
    p.switching
        .press(&p.ctx, &named(&all, &["Notes"]), true, NOW);
    p.until(Switching::shows_a_question);
    assert_eq!(p.yes(), "Notes is switched on.");
    let theirs = RegValue {
        kind: RegValue::BINARY,
        data: vec![3; 12],
    };
    p.system.put_value(&record(), "Notes", theirs.clone());
    for what in ["switch on Notes", "switch off Notes"] {
        assert_eq!(p.switching.undoable(), Some(what));
        p.asks_back();
        let said = p.yes();
        assert!(said.contains("switched by something else since"), "{said}");
        assert_eq!(p.system.value(&record(), "Notes"), Some(theirs.clone()));
    }
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    p.asks_back();
    assert_eq!(p.yes(), "Undone: the entry is as it was.");
    assert_eq!(p.first_byte("Chat"), None);
    assert_eq!(p.switching.undoable(), None);
}

/// The old record is back and Windows shows the entry otherwise: it isn't said to be as it was.
#[test]
fn an_undo_windows_doesnt_show_is_said() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.yes();
    let stuck = FakeSystem::new();
    let off = RegValue {
        kind: RegValue::BINARY,
        data: vec![3; 12],
    };
    stuck.put_value(&record(), "Chat", off);
    p.switching.watch = p.mine.watch(&stuck);
    p.asks_back();
    let said = p.yes();
    assert!(said.contains("doesn't say what it said before"), "{said}");
    assert!(!said.contains("Undone"), "{said}");
    assert_eq!(p.first_byte("Chat"), None);
}

/// Where no real switch is allowed every button says so, and pressing does nothing.
#[test]
fn a_closed_page_says_why_and_does_nothing() {
    let mut p = Page::new();
    p.switching.closed = Some("Later.");
    let all = listed();
    for names in [&["Chat"][..], &[]] {
        let off = p.switching.off(&named(&all, names), false, NOW);
        assert_eq!(off.as_deref(), Some("Later."));
    }
    p.press(&["Chat"], false);
    p.switching.look(&p.ctx);
    assert!(p.switching.idle() && p.switching.session.is_none());
    // Started as administrator is known before the press too.
    assert!(shut(Closed::Raised).contains("Start it normally"));
}

/// Nothing is written while the version isn't known, however the press came.
#[test]
fn an_unknown_windows_is_never_written_to() {
    let mut p = Page::new();
    let all = listed();
    p.switching
        .press(&p.ctx, &named(&all, &["Chat"]), false, None);
    assert!(p.switching.idle() && p.switching.session.is_none());
    assert_eq!(p.first_byte("Chat"), None);
}

/// "Off" as another program writes it, with a time of its own.
fn off_by_another() -> RegValue {
    RegValue {
        kind: RegValue::BINARY,
        data: vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
    }
}

/// Windows reports an error although something is written: it isn't called unchanged, and the undo
/// is offered. `written`: what stands there after it; none: what the switch writes.
fn half_failed(written: Option<RegValue>) -> (Page, String) {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    let Yes::Switch { preview, .. } = &p.switching.asking().unwrap().yes else {
        panic!("another question");
    };
    let Change::SetValue { value, .. } = &preview.items()[0].change else {
        panic!("another change");
    };
    let value = written.unwrap_or_else(|| value.clone());
    p.system.before_op(Op::SetValue, 0, move |w| {
        w.put_value(&record(), "Chat", value);
    });
    let error = SysError::new(ErrorKind::Other, "a made-up error");
    p.system.fail(Op::SetValue, 0, error);
    let said = p.yes();
    assert!(said.contains("a made-up error"), "{said}");
    (p, said)
}

#[test]
fn a_switch_that_failed_halfway_isnt_called_unchanged() {
    let (mut p, said) = half_failed(None);
    assert!(!said.contains("Nothing was changed"), "{said}");
    assert!(said.contains("Chat may be switched off or not"), "{said}");
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    assert_eq!(p.asks_back().len(), 2);
    assert_eq!(p.yes(), "Undone: the entry is as it was.");
    assert_eq!(p.first_byte("Chat"), None);
    assert_eq!(p.switching.undoable(), None);
}

/// What stands there isn't, to the byte, what the failed switch writes: another program's record
/// stays and is named, on or off, and also when the entry itself is gone.
#[test]
fn an_undo_after_a_failure_leaves_a_foreign_record() {
    let on = RegValue {
        kind: RegValue::BINARY,
        data: vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    };
    for (theirs, gone) in [
        (on, false),
        (off_by_another(), false),
        (off_by_another(), true),
    ] {
        let (mut p, _) = half_failed(Some(theirs.clone()));
        if gone {
            p.mine.becomes("Chat", None);
        }
        p.asks_back();
        assert_eq!(
            p.yes(),
            "Chat was switched by something else since, so it stays as it is now."
        );
        assert_eq!(p.system.value(&record(), "Chat"), Some(theirs));
        assert_eq!(p.switching.undoable(), None, "it would say the same again");
    }
}

/// The entry is gone, and the record is still the failed switch's own: it is taken back.
#[test]
fn an_undo_after_a_failure_cleans_up_for_an_entry_that_is_gone() {
    let (mut p, _) = half_failed(None);
    p.mine.becomes("Chat", None);
    p.asks_back();
    assert!(p.yes().starts_with("Chat: undone."));
    assert_eq!(p.first_byte("Chat"), None);
}

/// The next `times` tries to put the registry on the disk fail.
fn the_disk_says_no(p: &Page, times: usize) {
    for _ in 0..times {
        let no = SysError::new(ErrorKind::Other, "the disk said no");
        p.system.fail(Op::FlushKey, 0, no);
    }
}

/// Chat switched off, and Windows couldn't put its record on the disk.
fn not_on_the_disk() -> Page {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    the_disk_says_no(&p, 1);
    let said = p.yes();
    assert!(!said.contains("Nothing was changed"), "{said}");
    assert!(!said.contains("is switched off"), "{said}");
    assert!(said.contains("Chat may be switched off or not"), "{said}");
    assert!(said.contains("Look at the list again"), "{said}");
    assert_eq!(p.first_byte("Chat"), Some(3), "it is written");
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    p
}

/// Whether the disk takes it by the time of the undo or not, the old record comes back.
#[test]
fn a_switch_that_isnt_on_the_disk_is_told_as_open_and_can_be_undone() {
    for still_not in [false, true] {
        let mut p = not_on_the_disk();
        // As the engine opens for the undo.
        the_disk_says_no(&p, usize::from(still_not));
        assert_eq!(p.asks_back().len(), 2);
        assert_eq!(p.yes(), "Undone: the entry is as it was.");
        assert_eq!(p.first_byte("Chat"), None);
        assert_eq!(p.switching.undoable(), None);
    }
}

/// The page opens again and the disk still says no: the switch is told as open, with its undo.
#[test]
fn an_open_switch_is_told_when_the_page_opens() {
    let mut p = not_on_the_disk();
    p.switching.said = None;
    p.switching.undo = None;
    the_disk_says_no(&p, 1);
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    assert_eq!(p.switching.said(), Some(OPEN));
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    // On the disk by now: an ordinary switch, and the words of an open one go.
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let held = "It is on the disk now and holds: switch off Chat.";
    assert_eq!(p.switching.said(), Some(held));
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
}

/// Stopped in the middle, and as the page opens the disk still says no: both are said.
#[test]
fn a_cut_switch_that_isnt_on_the_disk_says_both() {
    let mut p = Page::new();
    p.press(&["Chat", "Notes"], false);
    p.until(Switching::shows_a_question);
    p.system.crash_after(0);
    // As the engine opens after it.
    the_disk_says_no(&p, 1);
    p.switching.answer(true);
    p.until(Switching::idle);
    let may = "It may have switched something: look at the list. Undo puts the old record back.";
    let both = format!("{CUT} {may} {CUT_OPEN}");
    assert_eq!(p.switching.said(), Some(&*both));
    assert_eq!(p.switching.undoable(), Some("switch off 2 entries"));
}

/// Stopped before anything was written, and the disk says no: nobody knows that yet, so it isn't said
/// that something was switched. Once the disk takes it, it is known.
#[test]
fn a_cut_before_the_write_isnt_called_a_switch() {
    let mut p = Page::new();
    p.press(&["Chat"], false);
    p.until(Switching::shows_a_question);
    p.system.crash_before(Op::SetValue);
    the_disk_says_no(&p, 1);
    p.switching.answer(true);
    p.until(Switching::idle);
    let said = p.switching.said().unwrap().to_string();
    assert!(said.starts_with(CUT), "{said}");
    assert!(!said.contains("already switched"), "{said}");
    assert!(said.contains("may have switched something"), "{said}");
    assert_eq!(p.first_byte("Chat"), None);
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    assert_eq!(p.switching.said(), Some(NOT_HELD));
    assert_eq!(p.switching.undoable(), None);
}

const NOT_HELD: &str =
    "This switch doesn't hold, the record is as it was before it: switch off Chat.";

/// A restart took the open switch back, or something else wrote the record: the next opening says so,
/// once, in place of what was said while it was open.
#[test]
fn an_open_switch_that_didnt_hold_is_told_when_the_page_opens() {
    for foreign in [false, true] {
        let mut p = not_on_the_disk();
        assert!(p.switching.said().unwrap().contains("may be switched off"));
        if foreign {
            p.system.put_value(&record(), "Chat", off_by_another());
        } else {
            let mut windows = p.system.clone();
            mcl_changes::System::reg_delete_value(&mut windows, &record(), "Chat").unwrap();
        }
        p.switching.look(&p.ctx);
        assert!(p.until(Switching::idle), "the list is read again");
        let unclear = "This switch, or its undo, may not hold as it was made: switch off Chat. Look at the list.";
        let want = if foreign { unclear } else { NOT_HELD };
        assert_eq!(p.switching.said(), Some(want));
        assert_eq!(p.switching.undoable(), None);
        p.switching.said = None;
        p.switching.look(&p.ctx);
        p.until(Switching::idle);
        assert_eq!(p.switching.said(), None, "once");
    }
}

/// Two entries switched off. As they are undone another program has written one, so that one stays, and
/// the disk refuses the other. Once that undo is on the disk it isn't said that the undo holds: one of
/// the two is still switched off.
#[test]
fn an_undo_of_which_one_entry_stands_isnt_told_as_whole() {
    let mut p = Page::new();
    p.press(&["Chat", "Notes"], false);
    p.until(Switching::shows_a_question);
    assert_eq!(p.yes(), "2 entries are switched off.");
    p.asks_back();
    p.system.put_value(&record(), "Notes", off_by_another());
    the_disk_says_no(&p, 1);
    p.yes();
    assert_eq!(p.first_byte("Chat"), None, "undone");
    assert_eq!(p.first_byte("Notes"), Some(3), "still off");
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let said = p.switching.said().unwrap();
    assert!(!said.contains("Its undo is on the disk"), "{said}");
    assert!(said.contains("may not hold as it was made"), "{said}");
}

/// Another order is what settles it: its own words come first, then what became of the open switch.
#[test]
fn an_open_switch_that_the_next_order_settles_is_told_after_it() {
    let mut p = not_on_the_disk();
    p.press(&["Notes"], false);
    p.until(Switching::shows_a_question);
    let held = "It is on the disk now and holds: switch off Chat.";
    assert_eq!(p.yes(), format!("Notes is switched off. {held}"));
    // A no says only that.
    let mut p = not_on_the_disk();
    p.press(&["Notes"], false);
    p.until(Switching::shows_a_question);
    p.switching.answer(false);
    assert_eq!(p.switching.said(), Some(held));
}

/// Each way an open switch or undo can end has its words; several are one sentence.
#[test]
fn what_became_of_an_open_switch_has_its_words() {
    let mut p = not_on_the_disk();
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    own_changes::let_go(p.dir.path());
    let act = Act::SwitchStartup;
    let (own, _) = own_changes::door::tried(act, p.dir.path(), p.system.clone());
    let all: Vec<BatchView> = own.batches().cloned().collect();
    let id = all[0].id;
    let seq = *all[0].steps.keys().next().unwrap();
    // `rest`: how the switch's other entries stand, settled before.
    let with = |found: &[(Found, Status)], rest: &[Status]| {
        let mut all = all.clone();
        let one = all[0].steps[&seq].clone();
        let stand = found.iter().map(|(_, s)| s).chain(rest);
        for (n, status) in (seq..).zip(stand) {
            let mut step = one.clone();
            step.status = status.clone();
            all[0].steps.insert(n, step);
        }
        let found = (seq..).zip(found).map(|(n, (f, _))| (id, n, f.clone()));
        settled(&found.collect::<Vec<_>>(), &all, &[]).unwrap_or_default()
    };
    // As the engine has a step stand after it found this.
    let after = |f: &Found| match f {
        Found::Applied | Found::NotUndone => Status::Done,
        Found::NotApplied => Status::Failed { partial: false },
        Found::Partial => Status::Failed { partial: true },
        Found::Undone => Status::Undone,
        Found::Purged => Status::Purged,
        Found::Unknown(why) => Status::Unknown(why.clone()),
    };
    let said = |found: &[Found]| {
        let found: Vec<_> = found.iter().map(|f| (f.clone(), after(f))).collect();
        with(&found, &[])
    };
    assert!(said(&[Found::Applied]).contains("holds"));
    assert!(said(&[Found::Undone]).starts_with("Its undo is on the disk"));
    assert!(said(&[Found::NotUndone]).contains("this switch stands"));
    assert_eq!(said(&[Found::NotApplied]), NOT_HELD);
    let mixed = said(&[Found::Applied, Found::NotApplied]);
    assert!(mixed.ends_with("Look at the list."), "{mixed}");
    // It couldn't be read: that isn't said to be a switch that didn't hold.
    let unread = said(&[Found::Unknown("couldn't be read: no".into())]);
    assert!(unread.contains("may not hold"), "{unread}");
    // One entry of a switch settled, and another that stands otherwise: never told as whole.
    for (f, other) in [
        (Found::Applied, Status::Undone),
        (Found::Applied, Status::Failed { partial: false }),
        (Found::Applied, Status::Unknown("another".into())),
        (Found::Undone, Status::Done),
        (Found::Undone, Status::Unknown("another".into())),
        (Found::NotApplied, Status::Done),
        (Found::NotUndone, Status::Undone),
    ] {
        let one = [(f.clone(), after(&f))];
        let said = with(&one, std::slice::from_ref(&other));
        assert!(
            said.contains("may not hold"),
            "{f:?} beside {other:?}: {said}"
        );
    }
    for (f, other, want) in [
        (Found::Applied, Status::Done, "holds"),
        (Found::Undone, Status::Undone, "Its undo is on the disk"),
        (
            Found::Undone,
            Status::Failed { partial: false },
            "Its undo is on the disk",
        ),
        (Found::NotApplied, Status::Undone, "as it was before"),
        (Found::NotUndone, Status::Done, "this switch stands"),
    ] {
        let one = [(f.clone(), after(&f))];
        let said = with(&one, std::slice::from_ref(&other));
        assert!(said.contains(want), "{f:?} beside {other:?}: {said}");
    }
    assert_eq!(said(&[Found::Purged]), "");
    assert_eq!(settled(&[(id, 1, Found::Applied)], &all, &[id]), None);
    let mut two = all.clone();
    two.push(BatchView {
        id: id + 1,
        ..two[0].clone()
    });
    let found = [(id, 1, Found::Applied), (id + 1, 1, Found::NotApplied)];
    let two = settled(&found, &two, &[]).unwrap();
    assert!(two.contains("2 switches"), "{two}");
}

/// Undo is offered for the last switch; one before it that isn't on the disk is told all the same.
#[test]
fn an_older_open_switch_is_told_too() {
    let mut p = not_on_the_disk();
    // As the engine opens for the next switch and right before it, whose own record reaches the disk.
    the_disk_says_no(&p, 2);
    p.press(&["Notes"], false);
    p.until(Switching::shows_a_question);
    assert_eq!(p.yes(), "Notes is switched off.");
    p.switching.said = None;
    the_disk_says_no(&p, 1);
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let told = "Another switch, or its undo, may not hold after a restart: switch off Chat.";
    assert_eq!(p.switching.said(), Some(told));
    assert_eq!(p.switching.undoable(), Some("switch off Notes"));
    // What was said of the last order isn't written over.
    p.switching.said = Some("something".into());
    the_disk_says_no(&p, 1);
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    assert_eq!(p.switching.said(), Some("something"));
    // On the disk by now.
    p.switching.look(&p.ctx);
    p.until(Switching::idle);
    let held = "It is on the disk now and holds: switch off Chat.";
    assert_eq!(p.switching.said(), Some(held));
}

/// Each open switch is told once, by the one sentence that is about it.
#[test]
fn several_open_ones_are_told_together() {
    let long = "switch off ".to_string() + &"x".repeat(200);
    let all = [(1, &*long), (2, "switch off B"), (3, "switch off C")];
    assert!(still_open(None, Some(9), &[]).is_empty());
    assert_eq!(still_open(None, Some(1), &all[..1]), [OPEN]);
    assert_eq!(still_open(Some(1), Some(1), &all[..1]), [CUT_OPEN]);
    // The one that was cut wrote nothing, and an older one is open.
    let older = still_open(Some(9), Some(2), &all[1..2]);
    assert_eq!(older.len(), 1);
    assert!(older[0].ends_with("switch off B."), "{older:?}");
    let two = still_open(None, Some(2), &all[..2]);
    assert_eq!((two.len(), &*two[0]), (2, OPEN));
    assert!(two[1].contains("switch off xxx"), "{two:?}");
    assert!(two[1].chars().count() < 140, "it fits: {two:?}");
    let more = still_open(None, Some(9), &all);
    let three = "3 other switches, or their undos, may not hold after a restart.";
    assert_eq!(more, [three]);
}

/// The undo is written and isn't on the disk: it is said, and offered again until it is.
#[test]
fn an_undo_that_isnt_on_the_disk_is_said_and_offered_again() {
    let mut p = not_on_the_disk();
    p.asks_back();
    the_disk_says_no(&p, 1);
    let said = p.yes();
    assert!(said.contains("couldn't be put on the disk"), "{said}");
    assert!(!said.contains("not undone"), "{said}");
    assert_eq!(p.first_byte("Chat"), None);
    assert_eq!(p.switching.undoable(), Some("switch off Chat"));
    // The engine finds it done as it opens.
    assert!(p.asks_back().is_empty());
    assert_eq!(p.switching.said(), Some(NOTHING_LEFT));
    assert_eq!(p.switching.undoable(), None);
}

/// The look afterwards covers an open switch too: one that hit another entry is taken back.
#[test]
fn an_open_switch_that_hit_another_entry_is_taken_back() {
    for back_on_disk in [true, false] {
        let mut p = Page::new();
        p.press(&["Chat"], false);
        p.until(Switching::shows_a_question);
        let mine = p.mine.clone();
        p.system.before_op(Op::SetValue, 0, move |_| {
            mine.becomes("Chat", Some("evil.exe"));
        });
        the_disk_says_no(&p, if back_on_disk { 1 } else { 2 });
        let said = p.yes();
        assert!(said.contains("so its switch was taken back"), "{said}");
        assert_eq!(!said.contains("Undo tries again"), back_on_disk, "{said}");
        assert_eq!(p.first_byte("Chat"), None);
        assert_eq!(p.switching.undoable().is_none(), back_on_disk);
    }
}

/// An undo that isn't on the disk is looked at too: the entry became another one under it.
#[test]
fn an_open_undo_that_hit_another_entry_is_said() {
    let mut p = not_on_the_disk();
    p.asks_back();
    let mine = p.mine.clone();
    p.system.before_op(Op::FlushKey, 0, move |_| {
        mine.becomes("Chat", Some("evil.exe"));
    });
    the_disk_says_no(&p, 1);
    let said = p.yes();
    assert!(
        said.contains("Chat became another entry while it was undone"),
        "{said}"
    );
    assert!(said.contains("evil.exe"), "{said}");
    assert!(said.contains("couldn't be put on the disk"), "{said}");
}

/// Several at once are one sentence, so it stays in its column.
#[test]
fn several_open_switches_are_said_in_one_sentence() {
    let mut p = Page::new();
    p.press(&["Chat", "Notes"], false);
    p.until(Switching::shows_a_question);
    the_disk_says_no(&p, 1);
    let said = p.yes();
    assert!(
        said.starts_with("2 entries may be switched off or not"),
        "{said}"
    );
    assert_eq!(said.matches("may be").count(), 1, "{said}");
    p.asks_back();
    // Each entry's undo goes to the disk by itself.
    the_disk_says_no(&p, 2);
    let said = p.yes();
    assert!(
        said.starts_with("2 entries: Windows' old record is back"),
        "{said}"
    );
    assert_eq!(p.first_byte("Notes"), None);
}
