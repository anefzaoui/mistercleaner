//! A page of Debloat run without a window, for the tests of the newer pages.

use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui::{Context, Event, Modifiers, RawInput, Rect, pos2, vec2};

use super::{State, debloat};
use crate::nav::DEBLOAT;
use crate::text::{self, Seen};

pub struct Page {
    ctx: Context,
    at: usize,
    pub st: State,
    pub drawn: Vec<Seen>,
    pub copied: Vec<String>,
    /// Each control's and row's role and name, as screen readers get them, and whether it is on.
    pub said: Vec<(Role, String, bool)>,
}

impl Page {
    /// The page `id`, drawn until `reading` is no longer said.
    pub fn of(id: &str, st: State, reading: &str) -> Page {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = Page {
            ctx,
            at: DEBLOAT.iter().position(|p| p.id == id).unwrap(),
            st,
            drawn: Vec::new(),
            copied: Vec::new(),
            said: Vec::new(),
        };
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            page.frame(vec![]);
            if !page.shows(reading) {
                break;
            }
            assert!(Instant::now() < end, "still {reading}");
            std::thread::sleep(Duration::from_millis(5));
        }
        page.frame(vec![]);
        page
    }

    pub fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 751.0))),
            events,
            ..RawInput::default()
        };
        // The content area, as the smallest window gives it to the page.
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
        let (at, st) = (self.at, &mut self.st);
        text::take_drawn();
        let mut out = self.ctx.run_ui(input, |ui| {
            debloat(ui, area, at, st);
        });
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        let copied = out.platform_output.commands.iter();
        self.copied = copied
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        if let Some(update) = out.platform_output.accesskit_update.take() {
            let node = |n: &egui::accesskit::Node| {
                let name = n.label().or_else(|| n.value())?.to_owned();
                Some((n.role(), name, !n.is_disabled()))
            };
            self.said = update.nodes.iter().filter_map(|(_, n)| node(n)).collect();
        }
    }

    pub fn shows(&self, words: &str) -> bool {
        self.drawn.iter().any(|s| s.text.contains(words))
    }

    pub fn says(&self, words: &str) -> bool {
        self.said.iter().any(|(_, name, _)| name.starts_with(words))
    }

    /// A click on the first text that is exactly `words`.
    pub fn click(&mut self, words: &str) {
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
        self.frame(vec![]);
    }
}
