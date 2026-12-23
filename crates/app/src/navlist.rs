//! What the app's two lists of places, the sections on the left (app.rs) and a section's pages
//! beside them (pages/mod.rs), have in common for people who use a screen reader or the keys
//! (#130): each place is a tab with its name, whether it is the open one and which of how many it
//! is, Tab goes from one to the next, Enter or Space opens it, and the one with the keys has the
//! focus mark. How they look is their own.

use egui::accesskit::{Orientation, Role};
use egui::{Color32, Id, Rect, Response, Sense, Ui, UiBuilder, WidgetInfo};

use crate::list;

pub struct NavList {
    /// Its places are made in it, so that a screen reader finds them there.
    inside: Ui,
}

impl NavList {
    /// A list called `name`, with `n` places in `area`.
    pub fn new(ui: &mut Ui, name: &str, n: usize, area: Rect) -> NavList {
        let id = ui.scope_id().with(("nav-list", name));
        // Its place in the tree is where it is made: without a parent it would hang on the window,
        // after everything else in it.
        ui.ctx().register_accesskit_parent(id, ui.unique_id());
        ui.ctx().accesskit_node_builder(id, |b| {
            b.set_role(Role::TabList);
            b.set_label(name);
            b.set_orientation(Orientation::Vertical);
            b.set_size_of_set(n);
            b.set_bounds(list::bounds(area));
        });
        let inside = UiBuilder::new().max_rect(area).accessibility_parent(id);
        NavList {
            inside: ui.new_child(inside),
        }
    }

    /// The place at `r`: whether it is hovered or clicked (Enter and Space click it too).
    pub fn place(&self, id: Id, r: Rect) -> Response {
        self.inside.interact(r, id, Sense::click())
    }

    /// Tells what place `n` is called and whether it is `open`.
    pub fn tell(&self, resp: &Response, n: usize, name: &str, open: bool) {
        resp.widget_info(|| WidgetInfo::labeled(Role::Tab, true, name));
        resp.ctx.accesskit_node_builder(resp.id, |b| {
            b.set_selected(open);
            b.set_position_in_set(n);
        });
    }

    /// The focus mark at `r`, over what is drawn there: only on the place that has the keys, and
    /// only for someone using them.
    pub fn mark(&self, resp: &Response, r: Rect, colour: Color32) {
        if resp.has_focus() && list::keyboard_in_use(&resp.ctx) {
            list::focus_mark(&self.inside, r, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::accesskit::{Action, ActionRequest, Node, NodeId, TreeId};
    use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2, vec2};

    use super::*;
    use crate::nav::Section;

    /// One of the two lists, run frame by frame without a window.
    struct Harness {
        ctx: Context,
        app: crate::app::App,
        nodes: Vec<(NodeId, Node)>,
        focus: Option<NodeId>,
        shapes: String,
    }

    impl Harness {
        fn new(section: Section) -> Harness {
            let ctx = Context::default();
            ctx.enable_accesskit();
            let start = Some((section, None));
            let mut h = Harness {
                ctx,
                app: crate::app::App::new(start, crate::theme::Choice::Light),
                nodes: Vec::new(),
                focus: None,
                shapes: String::new(),
            };
            h.frame(vec![]);
            h.frame(vec![]);
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 669.0))),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let mut out = self.ctx.run_ui(input, |ui| app.nav_lists(ui));
            out.textures_delta.clear();
            self.shapes = format!("{:?}", out.shapes);
            if let Some(u) = out.platform_output.accesskit_update {
                self.focus = Some(u.focus);
                self.nodes = u.nodes;
            }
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
            self.frame(vec![]);
        }

        fn click(&mut self, pos: Pos2) {
            for pressed in [true, false] {
                self.frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            self.frame(vec![Event::PointerGone]);
            self.frame(vec![]);
        }

        fn node(&self, id: NodeId) -> &Node {
            let found = self.nodes.iter().find(|(i, _)| *i == id);
            &found.expect("a node of the tree").1
        }

        /// The places of the list called `name`.
        fn places(&self, name: &str) -> Vec<(NodeId, Node)> {
            let mut lists = self
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::TabList && n.label() == Some(name));
            let (_, list) = lists.next().expect("the list");
            assert!(lists.next().is_none(), "one list called {name}");
            // They are in a node without a name, which Windows leaves out.
            assert_eq!(list.children().len(), 1);
            let inside = self.node(list.children()[0]);
            assert_eq!(inside.role(), Role::GenericContainer);
            assert_eq!(list.size_of_set(), Some(inside.children().len()));
            let places = inside.children().iter();
            places.map(|id| (*id, self.node(*id).clone())).collect()
        }

        /// The name of the one with the keys.
        fn said(&self) -> String {
            let focus = self.node(self.focus.expect("a focus"));
            focus.label().unwrap_or_default().to_string()
        }

        fn open(&self, name: &str) -> Vec<String> {
            let places = self.places(name);
            let open = places.iter().filter(|(_, n)| n.is_selected() == Some(true));
            open.map(|(_, n)| n.label().unwrap_or_default().to_string())
                .collect()
        }
    }

    #[test]
    fn each_place_has_its_name_its_state_and_its_number() {
        for section in [
            Section::SysInfo,
            Section::Tools,
            Section::Debloat,
            Section::Options,
        ] {
            let h = Harness::new(section);
            let labels = |name: &str| -> Vec<String> {
                let places = h.places(name);
                for (n, (_, place)) in places.iter().enumerate() {
                    assert_eq!(place.role(), Role::Tab);
                    assert_eq!(place.position_in_set(), Some(n));
                    assert!(place.is_selected().is_some());
                    assert!(place.supports_action(Action::Click));
                }
                let names = places.iter().map(|(_, p)| p.label().unwrap_or_default());
                names.map(str::to_string).collect()
            };
            let sections: Vec<_> = Section::ALL.iter().map(|s| s.label()).collect();
            assert_eq!(labels("Sections"), sections);
            let pages: Vec<_> = section.pages().iter().map(|p| p.label).collect();
            assert_eq!(labels(section.label()), pages);
            assert_eq!(h.open("Sections"), [section.label()]);
            assert_eq!(h.open(section.label()), [pages[0]]);
        }
    }

    /// Tab goes through every place, in the order it is drawn; Enter and Space open one.
    #[test]
    fn the_keys_reach_and_open_every_place() {
        let mut h = Harness::new(Section::SysInfo);
        let pages = Section::SysInfo.pages();
        let mut all: Vec<_> = Section::ALL.iter().map(|s| s.label()).collect();
        all.extend(pages.iter().map(|p| p.label));
        for name in &all {
            h.press(Key::Tab);
            assert_eq!(h.said(), *name);
        }
        h.press(Key::Enter);
        assert_eq!(h.open("System Info"), [pages[pages.len() - 1].label]);
        assert_eq!(h.said(), all[all.len() - 1], "the keys stay there");
        let mut h = Harness::new(Section::SysInfo);
        h.press(Key::Tab);
        h.press(Key::Space);
        assert_eq!(h.open("Sections"), [Section::ALL[0].label()]);
    }

    /// The mark is drawn for the keys, goes along with them, and never shows for the mouse.
    #[test]
    fn the_mark_shows_for_the_keys_and_not_for_the_mouse() {
        let mut h = Harness::new(Section::SysInfo);
        let plain = h.shapes.clone();
        h.press(Key::Tab);
        let first = h.shapes.clone();
        assert_ne!(first, plain, "a mark on the first section");
        h.press(Key::Tab);
        assert_ne!(h.shapes, first, "it went to the second");
        // The mouse takes it away again: a click on the open page leaves the first picture.
        let (_, page) = h.places("System Info").remove(0);
        let at = page.bounds().expect("bounds");
        h.click(pos2(at.x0 as f32 + 20.0, at.y0 as f32 + 10.0));
        assert_eq!(h.shapes, plain, "the same picture as before the keys");
    }

    /// A screen reader opens a place itself.
    #[test]
    fn a_reader_opens_a_place() {
        let mut h = Harness::new(Section::SysInfo);
        let (target_node, place) = h.places("System Info").remove(2);
        h.frame(vec![Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]);
        h.frame(vec![]);
        assert_eq!(h.open("System Info"), [place.label().expect("a name")]);
    }
}
