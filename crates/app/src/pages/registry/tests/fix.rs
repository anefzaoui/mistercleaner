//! Fixing, on the page, over the stand-in: each step from the question to the undo, by the mouse
//! and the keys.

use std::cell::Cell;
use std::rc::Rc;

use super::super::fix as fix_page;
use super::*;
use crate::registry::fix::demo::{FILE, StandIn};
use crate::registry::fix::{Became, Failed, NoFile, StaysOut, Why};

/// Of the made-up PC's issues, the account's own; the others are everyone's.
const OWN: usize = 6;

/// The page after its scan with every issue ticked, over a stand-in changed by `change`.
fn page(change: impl FnOnce(&mut StandIn)) -> Page {
    let mut page = Page::shown("1");
    let mut fixer = StandIn::new(demo::pc());
    change(&mut fixer);
    page.st.fixing = fix_page::Fix::new(Box::new(fixer));
    page.st.scan.tick_all(true);
    page.frame(vec![]);
    page
}

impl Page {
    fn texts(&mut self) -> Vec<String> {
        self.frame(vec![]).into_iter().map(|(s, _)| s).collect()
    }

    /// Whether a text that is drawn has `part` in it.
    fn has(&mut self, part: &str) -> bool {
        self.texts().iter().any(|s| s.contains(part))
    }

    /// Clicks the last drawn text that is `label`: a box lies over the page.
    fn press(&mut self, label: &str) {
        let drawn = self.frame(vec![]);
        let at = drawn.iter().rfind(|(s, _)| s == label);
        let at = at.unwrap_or_else(|| panic!("no {label}: {drawn:?}")).1;
        self.click(at + vec2(4.0, 6.0));
        for _ in 0..2 {
            self.frame(vec![]);
        }
    }

    fn key(&mut self, key: Key) {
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

    /// Until nothing is under way any more.
    fn settle(&mut self) {
        for _ in 0..60 {
            self.frame(vec![]);
        }
    }

    fn scan_again(&mut self) {
        let ctx = self.ctx.clone();
        self.st.start(&ctx);
        self.st.show_state("1");
    }
}

/// As in every build people get: no fixer, so Fix is off and says so.
#[test]
fn without_a_fixer_nothing_can_be_fixed() {
    let mut page = Page::shown("1");
    page.st.scan.tick_all(true);
    assert!(page.has("Fixing isn't available yet."));
    page.press("Fix selected Issues...");
    assert!(!page.st.fixing.busy());
    assert!(!page.has("Continue"));
}

#[test]
fn all_are_fixed_then_put_back() {
    let mut page = page(|_| {});
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    assert!(page.has("Fix 6 registry issues?"));
    assert!(page.has(FILE));
    assert!(page.has("Stays: 8 issues are everyone's"));
    assert!(page.has("programs you ran"));
    page.press("Continue");
    assert!(page.has("Issue 1 of 6"));
    assert_eq!(page.st.scan.issues.len(), n, "nothing is done yet");
    page.press("Fix all 6 issues");
    page.settle();
    let want = format!("6 issues fixed. Backup: {FILE}");
    assert!(page.has(&want), "{:?}", page.texts());
    assert_eq!(page.st.scan.issues.len(), n - OWN);
    assert!(page.st.scan.issues.iter().all(|i| i.finding.everyones()));

    page.press("Undo");
    page.settle();
    assert!(page.has("6 entries put back. Scan again"));
    assert!(!page.st.fixing.can_undo());
    page.scan_again();
    assert_eq!(page.st.scan.issues.len(), n);
    assert!(page.has("Scan complete."));
}

/// The scan after a fix looks at the PC that was fixed.
#[test]
fn a_new_scan_doesnt_find_what_was_fixed() {
    let mut page = page(|_| {});
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.scan_again();
    assert_eq!(page.st.scan.issues.len(), n - OWN);
}

#[test]
fn one_by_one_goes_on_to_the_next() {
    let mut page = page(|_| {});
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Previous");
    assert!(page.has("Issue 1 of 6"), "there is none before it");
    page.press("Next");
    assert!(page.has("Issue 2 of 6"));
    page.press("Fix this issue");
    page.settle();
    assert_eq!(page.st.scan.issues.len(), n - 1);
    assert!(page.has("Issue 3 of 6"));
    assert!(page.has("Fix the 5 left"));
    page.press("Previous");
    assert!(page.has("It is fixed."));
    page.press("Fix this issue");
    page.settle();
    assert_eq!(page.st.scan.issues.len(), n - 1, "not a second time");
    page.press("Close");
    assert!(page.has("1 issue fixed. Backup:"));
    page.press("Undo");
    page.settle();
    assert!(page.has("1 entry put back."));
}

/// Two fixes of the same walk are undone together.
#[test]
fn undo_takes_every_fix_of_the_walk() {
    let mut page = page(|_| {});
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix this issue");
    page.settle();
    page.press("Fix the 5 left");
    page.settle();
    assert!(page.has("6 issues fixed."));
    page.press("Undo");
    page.settle();
    assert!(page.has("6 entries put back."));
}

/// Enter does nothing in either box before a button has the keys; Escape changes nothing.
#[test]
fn enter_alone_fixes_nothing() {
    let mut page = page(|_| {});
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.key(Key::Enter);
    assert!(page.has("Fix 6 registry issues?"));
    page.press("Continue");
    page.key(Key::Enter);
    page.settle();
    assert!(page.has("Issue 1 of 6"));
    page.key(Key::Escape);
    page.settle();
    assert!(!page.st.fixing.busy());
    assert_eq!(page.st.scan.issues.len(), n);
    assert!(
        page.has("Scan complete."),
        "nothing was done: the scan's line"
    );
}

#[test]
fn without_the_backup_file_nothing_is_fixed_until_the_person_says_so() {
    let mut page = page(|f| f.no_file = Some(NoFile::Folder));
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert!(page.has("Fix without a backup file?"));
    assert_eq!(page.st.scan.issues.len(), n);
    page.press("Fix without it");
    page.settle();
    assert!(page.says("6 issues fixed."));
}

/// The tick for the file taken away: none is asked for.
#[test]
fn no_file_is_written_when_none_is_wanted() {
    let mut page = page(|f| f.no_file = Some(NoFile::Folder));
    page.press("Fix selected Issues...");
    page.press("Save a backup file first");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert!(page.says("6 issues fixed."));
}

#[test]
fn what_is_left_stays_in_the_list_with_its_reason() {
    let sketch = "Example Sketch";
    let mut page = page(|f| f.refused = vec![sketch.into()]);
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert!(page.has("5 issues fixed, 1 left, not ticked any more."));
    let mut ids = 0..page.st.scan.issues.len();
    let id = ids
        .find(|i| page.st.scan.issues[*i].finding.data == sketch)
        .unwrap();
    assert!(!page.st.ticked(id));
    assert!(page.st.note(id).unwrap().contains(Why::Refused.text()));
}

/// What changed or went since the scan isn't asked about.
#[test]
fn what_changed_since_the_scan_is_left_out() {
    let mut page = page(|f| {
        f.change(|pc| {
            pc.remove(&mcl_registry::fake::hkcu(r"Software\Classes\.boat"));
            pc.put(r"C:\Program Files\Paper Boat\tray.exe");
        });
    });
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    assert!(page.has("Fix 4 registry issues?"), "{:?}", page.texts());
    let why = "Left out: 1 issue that can't be fixed now. The list says why.";
    assert!(page.has(why), "{:?}", page.texts());
    assert!(page.has("Gone since the scan: 1 issue."));
    assert_eq!(page.st.scan.issues.len(), n - 1, "the one that went");
}

#[test]
fn an_entry_that_stays_out_is_named_with_the_backup_file() {
    let mut page = page(|f| f.in_the_way = true);
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.press("Undo");
    page.settle();
    assert!(page.has("1 entry wasn't put back"));
    let all = page.texts().join(" ");
    assert!(all.contains("something is in its place again"), "{all}");
    assert!(all.contains(FILE), "{all}");
    page.press("Close");
    assert!(page.has("5 entries put back, 1 stays out."));
}

#[test]
fn a_stop_leaves_the_rest_as_it_was() {
    let mut page = page(|f| f.holds_at = Some(2));
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert!(page.has("Fixing 3 of 6 issues..."));
    assert_eq!(page.st.fixing.fraction(), Some(2.0 / 6.0));
    page.press("Stop");
    page.settle();
    assert!(page.has("2 issues fixed. You stopped it."));
    assert_eq!(page.st.scan.issues.len(), n - 2);
    assert_eq!(page.st.scan.ticked(), n - 2, "the rest is still ticked");
}

#[test]
fn a_fix_that_cant_start_says_so() {
    for failed in [Failed::Busy, Failed::Inside] {
        let mut page = page(|f| f.fails.set(Some(failed)));
        let n = page.st.scan.issues.len();
        page.press("Fix selected Issues...");
        page.press("Continue");
        page.press("Fix all 6 issues");
        page.settle();
        assert!(page.has(failed.text(false)), "{:?}", page.texts());
        assert_eq!(page.st.scan.issues.len(), n);
        assert!(!page.st.fixing.busy());
    }
}

#[test]
fn off_says_why() {
    let mut own = page(|_| {});
    let issues = own.st.scan.issues.iter_mut();
    issues.for_each(|i| i.ticked = i.finding.everyones());
    assert!(own.has("Everyone's issues need administrator rights"));
    own.press("Fix selected Issues...");
    assert!(!own.st.fixing.busy());

    let mut raised = page(|f| f.off = Some("Not as administrator."));
    assert!(raised.has("Not as administrator."));
    raised.press("Fix selected Issues...");
    assert!(!raised.st.fixing.busy());
}

/// The states the pictures are made of.
#[test]
fn each_made_up_state_of_a_fix_can_be_shown() {
    for (which, want) in [
        ("fix", "registry issues?"),
        ("fix-each", "Issue 1 of 6"),
        ("fix-running", "Fixing 2 of 6 issues..."),
        ("fix-no-file", "Fix without a backup file?"),
        ("fixed", "5 issues fixed, 1 left"),
        ("undone", "6 entries put back."),
        ("fix-stays-out", "1 entry wasn't put back"),
        ("fix-off", "without administrator rights"),
    ] {
        let mut page = Page::shown("none");
        page.st.stand_in(which);
        let ctx = page.ctx.clone();
        page.st.start(&ctx);
        page.st.show_state(which);
        assert!(page.has(want), "{which}: {:?}", page.texts());
    }
}

/// A row of which only a part is out says so.
#[test]
fn a_part_that_is_left_is_told() {
    let mut page = page(|_| {});
    let finding = page.st.scan.issues[0].finding.clone();
    page.st.take(&[(finding, Became::Partly)]);
    assert!(!page.st.ticked(0));
    assert!(page.st.note(0).unwrap().contains("Undo puts that back"));
}

/// The page after its scan, with two fixes made before.
fn with_earlier() -> Page {
    let mut page = page(|_| {});
    let fixer = StandIn::new(demo::pc()).with_earlier();
    page.st.fixing = fix_page::Fix::new(Box::new(fixer));
    page.settle();
    page
}

/// Nothing to show: no button. After a fix it is there, and the fix is in its list.
#[test]
fn past_fixes_comes_with_the_first_fix() {
    let mut page = page(|_| {});
    assert!(!page.has("Past fixes"));
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.press("Past fixes");
    for part in ["Today, 09:30", "can be undone", "Select a fix to undo it."] {
        assert!(page.says(part), "{part}: {:?}", page.texts());
    }
    assert!(!page.has("Delete for good"), "it is switched off");
    assert!(!page.has("Size"), "a fix holds no files");
}

/// A whole fix, from the list: the scan's line has no second Undo for it then.
#[test]
fn a_past_fix_is_undone() {
    let mut page = page(|_| {});
    let n = page.st.scan.issues.len();
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert!(page.st.fixing.can_undo());
    page.press("Past fixes");
    page.press("Today, 09:30");
    page.press("Undo");
    page.settle();
    assert!(page.has("Undone: 6 registry entries are back"));
    assert!(page.has("Scan for issues again"));
    assert!(page.has("undone"));
    assert!(!page.st.fixing.can_undo());
    page.press("Scan for Issues");
    page.st.show_state("1");
    page.settle();
    assert!(!page.st.fixing.past.shown());
    assert_eq!(page.st.scan.issues.len(), n);
}

/// One entry of a fix, from its own list; the others stay out.
#[test]
fn one_entry_of_a_past_fix_is_undone() {
    let mut page = with_earlier();
    page.press("Past fixes");
    page.press("20 December, 18:03");
    page.key(Key::Enter);
    page.settle();
    for part in ["Example Kite", "Kept", "HKCU\\Software"] {
        assert!(page.has(part), "{part}: {:?}", page.texts());
    }
    page.press("Example Kite");
    page.press("Undo");
    page.settle();
    assert!(page.has("Undone: 1 registry entry is back where it was."));
    assert!(page.has("partly undone: 2 registry entries are still kept"));
}

/// What is back already has no Undo.
#[test]
fn an_undone_fix_isnt_undone_again() {
    let mut page = with_earlier();
    page.press("Past fixes");
    page.press("2 December, 08:15");
    page.press("Undo");
    page.settle();
    assert!(!page.has("are back"));
    page.press("2 December, 08:15");
    page.key(Key::Enter);
    page.settle();
    page.press("Example Lamp");
    page.press("Undo");
    page.settle();
    assert!(page.has("Back where it was"), "{:?}", page.texts());
}

/// Something is in the place of an entry: it is named, with the backup file that has it.
#[test]
fn a_past_fix_names_what_stays_out() {
    let mut page = page(|f| f.in_the_way = true);
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.press("Past fixes");
    page.press("Today, 09:30");
    page.press("Undo");
    page.settle();
    let all = page.texts().join(" ");
    for part in [
        "5 of 6 registry entries are back.",
        "something is in its place again",
        FILE,
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
}

/// Neither works while the other does, and the ticked issues aren't fixed from behind the panel.
#[test]
fn the_panel_and_a_fix_keep_apart() {
    let mut page = page(|f| f.holds_at = Some(2));
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.press("Stop");
    page.settle();
    page.press("Past fixes");
    page.press("Fix selected Issues...");
    assert!(!page.st.fixing.busy());
    page.press("Back");
    assert!(page.has("2 issues fixed. You stopped it."));
    page.press("Fix selected Issues...");
    assert!(page.has("registry issues?"));
    page.press("Continue");
    page.press("Close");
}

/// The pictures of the panel.
#[test]
fn each_made_up_state_of_past_fixes_can_be_shown() {
    for (which, want) in [
        ("past-fixes", "The backup of 3 registry entries is kept."),
        ("past-entries", "Example Kite"),
        ("past-undone", "partly undone: 2 registry entries"),
    ] {
        let mut page = Page::shown("none");
        page.st.stand_in(which);
        let ctx = page.ctx.clone();
        page.st.start(&ctx);
        page.st.show_state(which);
        page.settle();
        assert!(page.has(want), "{which}: {:?}", page.texts());
    }
}

/// A name the file can't hold isn't the folder's fault.
#[test]
fn why_there_is_no_file_is_said() {
    for why in [NoFile::Name, NoFile::Folder] {
        let mut page = page(|f| f.no_file = Some(why));
        page.press("Fix selected Issues...");
        page.press("Continue");
        page.press("Fix all 6 issues");
        page.settle();
        assert!(page.has(why.text()), "{:?}", page.texts());
    }
}

/// One issue is fixed, then the next order can't start: "Nothing was changed" would be wrong.
#[test]
fn a_fix_that_cant_go_on_doesnt_deny_what_was_done() {
    for failed in [Failed::Busy, Failed::Inside] {
        assert_ne!(failed.text(true), failed.text(false));
        assert!(!failed.text(true).contains("Nothing was"));
    }
    let fails = Rc::new(Cell::new(None));
    let shared = fails.clone();
    let mut page = page(move |f| f.fails = shared);
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix this issue");
    page.settle();
    fails.set(Some(Failed::Inside));
    page.press("Fix this issue");
    page.settle();
    assert!(page.has(Failed::Inside.text(true)), "{:?}", page.texts());
    assert!(page.st.fixing.can_undo());
}

/// "Undo goes on with it": so the line still has its Undo, and it does.
#[test]
fn an_undo_that_came_back_in_part_can_be_ordered_again() {
    let mut page = page(|f| f.undo_in_part());
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    page.press("Undo");
    page.settle();
    let all = page.texts().join(" ");
    assert!(all.contains(StaysOut::Partly.text()), "{all}");
    page.press("Close");
    assert!(page.has("5 entries put back, 1 stays out."));
    page.press("Undo");
    page.settle();
    assert!(page.has("1 entry put back."), "{:?}", page.texts());
    assert!(!page.st.fixing.can_undo());
}

/// What belongs to administrators is left out before the question, with its reason in the list.
#[test]
fn what_couldnt_be_put_back_isnt_asked_about() {
    let mut page = page(|f| f.no_way_back = vec!["Example Sketch".into()]);
    page.press("Fix selected Issues...");
    assert!(page.has("Fix 5 registry issues?"), "{:?}", page.texts());
    assert!(page.has("Left out: 1 issue that can't be fixed now."));
    let issues = &page.st.scan.issues;
    let id = (0..issues.len()).find(|i| issues[*i].finding.data == "Example Sketch");
    assert!(
        page.st
            .note(id.unwrap())
            .unwrap()
            .contains(Why::NoWayBack.text())
    );
}

/// While fixing isn't there for people, each step that would change this PC asks by itself: not
/// only the button.
#[test]
fn every_step_asks_whether_fixing_is_there() {
    if crate::abilities::FIX_REGISTRY {
        return;
    }
    // From the start.
    let mut own = page(|f| f.real.set(true));
    let n = own.st.scan.issues.len();
    assert!(own.has("Fixing isn't available yet."));
    let chosen = own.st.scan.chosen();
    own.st.fixing.start(chosen, None);
    assert!(!own.st.fixing.busy());

    // The boxes are open already.
    let real = Rc::new(Cell::new(false));
    let shared = real.clone();
    let mut page = page(move |f| f.real = shared);
    page.press("Fix selected Issues...");
    page.press("Continue");
    real.set(true);
    page.press("Fix all 6 issues");
    page.settle();
    assert_eq!(page.st.scan.issues.len(), n);
    assert!(!page.st.fixing.can_undo());

    // Fixed already, on a made-up PC.
    real.set(false);
    page.press("Fix selected Issues...");
    page.press("Continue");
    page.press("Fix all 6 issues");
    page.settle();
    assert_eq!(page.st.scan.issues.len(), n - 6);
    real.set(true);
    page.st.fixing.undo();
    assert!(!page.st.fixing.busy());
    assert!(page.st.fixing.can_undo());
}
