//! The lists of Options as the window has them: one state for the four pages, saved by prefs.rs and
//! used by Custom Clean.

use egui::{Id, Rect, Ui, vec2};
use mcl_lists::schedule::Plan;
use mcl_lists::{Kept as Entry, List, Lists};

use super::{NOT_KEPT, NOT_YET, cookies, demo, exclude, include, parts, schedule};
use crate::prefs::Kept;

/// What an earlier run saved.
#[derive(Clone, Debug, Default)]
pub struct Saved {
    pub lists: Lists,
    pub plan: Plan,
    /// The saved plan isn't understood: nothing is planned.
    pub plan_unread: bool,
}

#[derive(Default)]
pub struct State {
    pub(super) saved: Saved,
    lists_changed: bool,
    plan_changed: bool,
    /// Made-up lists for a picture (`MCL_OPTIONS_DEMO`): never saved, never used.
    demo: Option<String>,
    looked_for_demo: bool,
    pub(super) exclude: exclude::Page,
    pub(super) include: include::Page,
    pub(super) cookies: cookies::Page,
    pub(super) schedule: schedule::Page,
}

impl State {
    /// Start with what an earlier run saved.
    pub fn use_saved(&mut self, saved: Saved) {
        *self = State {
            saved,
            ..State::default()
        };
    }

    pub fn lists(&self) -> Lists {
        self.saved.lists.clone()
    }

    /// The lists to save, once after a change.
    pub fn lists_to_save(&mut self) -> Option<Lists> {
        let changed = std::mem::take(&mut self.lists_changed);
        (changed && self.demo.is_none()).then(|| self.lists())
    }

    /// The plan to save, once after a change.
    pub fn plan_to_save(&mut self) -> Option<Plan> {
        let changed = std::mem::take(&mut self.plan_changed);
        (changed && self.demo.is_none()).then_some(self.saved.plan)
    }

    pub(super) fn lists_changed(&mut self) {
        self.lists_changed = true;
    }

    pub(super) fn plan_changed(&mut self) {
        self.saved.plan_unread = false;
        self.plan_changed = true;
    }

    /// The state a development switch asks for, once.
    fn look_for_demo(&mut self) {
        if std::mem::replace(&mut self.looked_for_demo, true) {
            return;
        }
        if let Some(which) = demo::asked_for() {
            self.saved = demo::saved(&which);
            self.demo = Some(which);
        }
    }
}

/// Whether page `id` of Options is one of these.
pub fn is_list(id: &str) -> bool {
    matches!(id, "cookies" | "include" | "exclude" | "scheduling")
}

/// Draws page `id` in `r`, right of the section's list of pages.
pub fn list_page(ui: &mut Ui, r: Rect, id: &str, st: &mut State, kept: Kept) {
    st.look_for_demo();
    let made_up = st.demo.clone();
    match id {
        "cookies" => cookies::page(ui, r, st, made_up.as_deref()),
        "include" => include::page(ui, r, st, made_up.as_deref()),
        "exclude" => exclude::page(ui, r, st),
        _ => schedule::page(ui, r, st, made_up.is_some()),
    }
    let unsure = st.saved.lists.unsure && id != "scheduling";
    if unsure {
        let size = vec2(104.0, parts::H);
        let at = Rect::from_min_size(r.max - vec2(16.0 + size.x, 32.0), size);
        if parts::push(ui, at, "They are right", false, None) {
            st.saved.lists.unsure = false;
            st.lists_changed();
        }
    }
    let said = match kept {
        _ if unsure => Some(UNSURE),
        Kept::No => Some(NOT_KEPT),
        Kept::NotYet => Some(NOT_YET),
        Kept::Yes => None,
    };
    if let Some(said) = said {
        let at = egui::pos2(r.min.x + 16.0, r.max.y - 20.0);
        parts::label(ui, Id::unique("options-kept"), at, said, false);
    }
}

/// Under a list that may miss something (`Lists::unsure`), beside the button that says it doesn't.
const UNSURE: &str = "Your settings couldn't be read in full. Is an entry missing here? Nothing is \
    analyzed until you say.";

/// Entries just taken out of a list, to put back.
pub struct Undo<T> {
    before: List<T>,
    after: List<T>,
}

/// "Remove" and, after it, "Put back", at the right of a page's list. True when `list` changed.
pub fn remove<T: Entry + Clone>(
    ui: &mut Ui,
    at: egui::Pos2,
    list: &mut List<T>,
    selected: &[usize],
    by_key: bool,
    undo: &mut Option<Undo<T>>,
) -> bool {
    let size = vec2(96.0, parts::H);
    let can = !selected.is_empty();
    let why = (!can).then_some("Select an entry in the list first.");
    let pressed = parts::push(ui, Rect::from_min_size(at, size), "Remove", false, why);
    if can && (pressed || by_key) {
        let before = list.clone();
        list.remove(selected);
        *undo = Some(Undo {
            before,
            after: list.clone(),
        });
        return true;
    }
    // Only while nothing else was changed since.
    undo.take_if(|u| u.after != *list);
    if undo.is_some() {
        let at = Rect::from_min_size(at + vec2(0.0, 34.0), size);
        if parts::push(ui, at, "Put back", false, None)
            && let Some(u) = undo.take()
        {
            *list = u.before;
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, pos2};
    use mcl_lists::schedule::Often;
    use mcl_lists::{Entry, Exclusion};

    use super::*;
    use crate::text::{Seen, take_drawn};

    struct Window {
        ctx: Context,
        st: State,
    }

    impl Window {
        fn new(which: &str) -> Window {
            let mut st = State::default();
            st.use_saved(demo::saved(which));
            Window {
                ctx: Context::default(),
                st,
            }
        }

        /// A frame of page `id`: what it drew with Windows' own text.
        fn frame(&mut self, id: &str, events: Vec<Event>) -> Vec<Seen> {
            let all = Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0));
            let input = RawInput {
                screen_rect: Some(all),
                events,
                ..RawInput::default()
            };
            take_drawn();
            // As the window gives it, right of the section's list.
            let body = Rect::from_min_max(pos2(256.0, 60.0), pos2(1008.0, 709.0));
            let mut out = self.ctx.run_ui(input, |ui| {
                list_page(ui, body, id, &mut self.st, Kept::Yes);
            });
            out.textures_delta.clear();
            take_drawn()
        }

        fn click(&mut self, id: &str, at: Pos2) {
            for pressed in [true, false] {
                let button = Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                self.frame(id, vec![Event::PointerMoved(at), button]);
            }
        }
    }

    fn at(drawn: &[Seen], text: &str) -> Pos2 {
        let one = drawn.iter().find(|d| d.text == text);
        let one = one.unwrap_or_else(|| panic!("{text:?} isn't drawn"));
        one.pos + vec2(4.0, 5.0)
    }

    /// The real pages in every made-up state, with all their text inside the page.
    #[test]
    fn every_page_draws_in_every_state() {
        for which in ["1", "empty", "unread", "unsure"] {
            for id in ["cookies", "include", "exclude", "scheduling"] {
                assert!(is_list(id));
                let mut w = Window::new(which);
                w.frame(id, vec![]);
                let drawn = w.frame(id, vec![]);
                assert!(!drawn.is_empty(), "{id} {which}");
                for d in &drawn {
                    assert!(d.pos.y < 709.0 && d.pos.x < 1000.0, "{id} {which}: {d:?}");
                }
                assert!(w.st.lists_to_save().is_none(), "drawing changes nothing");
                assert!(w.st.plan_to_save().is_none());
            }
        }
    }

    /// Only a click changes what is saved, once.
    #[test]
    fn a_choice_on_the_scheduling_page_is_saved_once() {
        let mut w = Window::new("empty");
        w.frame("scheduling", vec![]);
        let drawn = w.frame("scheduling", vec![]);
        w.click("scheduling", at(&drawn, "Every day"));
        let plan = w.st.plan_to_save().expect("a change");
        assert_eq!(plan.often, Often::Daily);
        assert!(w.st.plan_to_save().is_none());
        assert!(w.st.lists_to_save().is_none());
    }

    #[test]
    fn what_was_removed_can_be_put_back_until_the_list_changes() {
        let mut w = Window::new("1");
        let before = w.st.lists().exclude;
        w.frame("exclude", vec![]);
        let drawn = w.frame("exclude", vec![]);
        w.click("exclude", at(&drawn, r"D:\Work\Reports"));
        // Remove, then Put back, where the page has them.
        w.click("exclude", pos2(930.0, 137.0));
        assert_eq!(w.st.lists().exclude.0.len(), before.0.len() - 1);
        let saved = w.st.lists_to_save().expect("a change");
        let gone = Exclusion::folder(r"D:\Work\Reports").unwrap();
        assert!(!saved.exclude.0.contains(&Entry::Known(gone)));
        w.click("exclude", pos2(930.0, 171.0));
        assert_eq!(w.st.lists().exclude, before);
        assert!(w.st.lists_to_save().is_some());
        // Nothing to put back any more.
        w.click("exclude", pos2(930.0, 171.0));
        assert_eq!(w.st.lists().exclude, before);
    }

    /// Lists that may miss something stay so until the person says that they are right.
    #[test]
    fn unsure_lists_are_right_once_the_person_says_so() {
        let mut w = Window::new("unsure");
        for id in ["exclude", "cookies", "include"] {
            w.frame(id, vec![]);
            let drawn = w.frame(id, vec![]);
            assert!(drawn.iter().any(|d| d.text == UNSURE), "{id}");
        }
        assert!(w.st.lists().check().is_err());
        w.click("exclude", pos2(930.0, 690.0));
        let saved = w.st.lists_to_save().expect("a change");
        assert!(saved.check().is_ok());
        assert_eq!(saved.exclude, demo::saved("1").lists.exclude);
    }

    /// What is drawn is said to a screen reader where it is drawn, and what is off says why.
    #[test]
    fn hints_and_buttons_that_are_off_are_said() {
        use egui::accesskit::Role;
        for id in ["cookies", "include", "exclude", "scheduling"] {
            let mut st = State::default();
            st.use_saved(demo::saved("1"));
            let ctx = Context::default();
            ctx.enable_accesskit();
            let body = Rect::from_min_max(pos2(256.0, 60.0), pos2(1008.0, 709.0));
            let mut nodes = Vec::new();
            for _ in 0..2 {
                let mut out = ctx.run_ui(RawInput::default(), |ui| {
                    list_page(ui, body, id, &mut st, Kept::Yes);
                });
                out.textures_delta.clear();
                let update = out.platform_output.accesskit_update.expect("a tree");
                nodes = update.nodes.into_iter().map(|(_, n)| n).collect::<Vec<_>>();
            }
            for n in &nodes {
                if matches!(n.role(), Role::Button | Role::CheckBox) && n.is_disabled() {
                    assert!(n.description().is_some(), "{id}: {:?} is off", n.label());
                }
                if let Some(hint) = n.placeholder() {
                    assert_eq!(n.description(), Some(hint), "{id}");
                }
            }
        }
    }

    /// Made-up lists for a picture never reach the settings.
    #[test]
    fn a_made_up_state_is_never_saved() {
        let mut st = State {
            demo: Some("1".into()),
            ..State::default()
        };
        st.lists_changed();
        st.plan_changed();
        assert!(st.lists_to_save().is_none() && st.plan_to_save().is_none());
    }
}
