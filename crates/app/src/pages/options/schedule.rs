//! Options > Scheduling: when a clean would start by itself. The plan is kept and its next times are
//! shown; the task that would do it isn't made: that changes the PC, and stays off until it can be
//! undone.

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_lists::schedule::{DAYS, Often, When};

use super::demo;
use super::lists::State;
use super::parts;
use crate::pages::heading;
use crate::widgets::button;

// The button that would make the task is drawn off, and starts nothing.
const _: () = assert!(!crate::abilities::SCHEDULE, "no code makes the task yet");

/// Why "Start by itself" is off.
const OFF: &str = "Not available yet: nothing starts by itself. Your choice is kept, and this button \
                   comes once a clean can be undone and was tried on every Windows version.";

const OFTEN: [(&str, f32); 5] = [
    ("Never", 80.0),
    ("Every day", 100.0),
    ("Every week", 100.0),
    ("Every month", 110.0),
    ("Last day of a month", 160.0),
];

/// What the page remembers of a choice while another one is picked.
pub struct Page {
    weekday: u8,
    month_day: u8,
}

impl Default for Page {
    fn default() -> Page {
        Page {
            weekday: 0,
            month_day: 1,
        }
    }
}

impl Page {
    /// Choice `n` of [`OFTEN`].
    fn often(&self, n: usize) -> Often {
        match n {
            0 => Often::Never,
            1 => Often::Daily,
            2 => Often::Weekly(self.weekday),
            3 => Often::Monthly(self.month_day),
            _ => Often::LastOfMonth,
        }
    }
}

fn place(often: Often) -> usize {
    match often {
        Often::Never => 0,
        Often::Daily => 1,
        Often::Weekly(_) => 2,
        Often::Monthly(_) => 3,
        Often::LastOfMonth => 4,
    }
}

/// The clock on the wall.
fn now(made_up: bool) -> When {
    use chrono::{Datelike, Timelike};
    if made_up || cfg!(test) {
        return demo::NOW;
    }
    let now = chrono::Local::now();
    // Each fits: a month has 31 days at most.
    let small = |n: u32| u8::try_from(n).unwrap_or(0);
    When {
        year: now.year(),
        month: small(now.month()),
        day: small(now.day()),
        hour: small(now.hour()),
        minute: small(now.minute()),
    }
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State, made_up: bool) {
    heading(
        ui,
        r,
        "Scheduling",
        "When Windows starts Mister Cleaner to clean what is ticked in Custom Clean.",
    );
    let id = Id::unique("options-schedule");
    let before = st.saved.plan;
    let mut plan = before;
    let page = &mut st.schedule;
    match plan.often {
        Often::Weekly(day) => page.weekday = day,
        Often::Monthly(day) => page.month_day = day,
        _ => {}
    }
    let left = r.left() + 16.0;
    let mut y = r.top() + 72.0;
    let name = |ui: &mut Ui, y: f32, s: &str| {
        parts::label(ui, id.with(("name", s)), pos2(left, y + 7.0), s, false);
    };
    let x = left + 80.0;

    name(ui, y, "How often");
    let on = place(plan.often);
    if let Some(n) = parts::choices(ui, id.with("often"), pos2(x, y), "How often", &OFTEN, on) {
        plan.often = page.often(n);
    }
    y += 38.0;
    match plan.often {
        Often::Weekly(day) => {
            name(ui, y, "On");
            let days = DAYS.map(|d| (d, 84.0));
            let on = usize::from(day);
            if let Some(n) = parts::choices(ui, id.with("day"), pos2(x, y), "On", &days, on) {
                plan.often = Often::Weekly(u8::try_from(n).unwrap_or(0));
            }
            y += 38.0;
        }
        Often::Monthly(day) => {
            name(ui, y, "On day");
            let at = pos2(x, y);
            let day = parts::step(
                ui,
                id.with("month-day"),
                at,
                "Day of the month",
                day,
                (1, 28),
            );
            plan.often = Often::Monthly(day);
            y += 38.0;
        }
        Often::Never | Often::Daily | Often::LastOfMonth => {}
    }
    if plan.often != Often::Never {
        name(ui, y, "At");
        plan.hour = parts::step(ui, id.with("hour"), pos2(x, y), "Hour", plan.hour, (0, 23));
        let at = pos2(x + 92.0, y);
        plan.minute = parts::step(ui, id.with("minute"), at, "Minute", plan.minute, (0, 59));
        y += 40.0;
        let words = "Start it as soon as possible after a time the PC was off";
        if parts::check(ui, id.with("late"), pos2(x, y), words, plan.catch_up, true) {
            plan.catch_up = !plan.catch_up;
        }
        y += 24.0;
        let words = "Also when a notebook runs on its battery";
        let battery = plan.on_battery;
        if parts::check(ui, id.with("battery"), pos2(x, y), words, battery, true) {
            plan.on_battery = !plan.on_battery;
        }
        y += 36.0;
        parts::label(
            ui,
            id.with("next"),
            pos2(left, y),
            "It would start on:",
            false,
        );
        for (n, when) in plan.next(now(made_up), 3).iter().enumerate() {
            let at = pos2(x + 24.0, y + 20.0 + 18.0 * n as f32);
            parts::label(ui, id.with(("next", n)), at, &when.says(), true);
        }
    }

    let bottom = r.bottom() - 96.0;
    if st.saved.plan_unread {
        let said = "The saved plan couldn't be read, so none is used. Choose again to replace it.";
        parts::label(
            ui,
            id.with("unread"),
            pos2(left, bottom - 24.0),
            said,
            false,
        );
    }
    let r_button = Rect::from_min_size(pos2(left, bottom), vec2(130.0, 30.0));
    let resp = button(ui, r_button, "Start by itself", true, false);
    ui.ctx()
        .accesskit_node_builder(resp.id, |b| b.set_description(OFF));
    let width = r.right() - 16.0 - left;
    let at = pos2(left, r_button.bottom() + 10.0);
    parts::lines(ui, id.with("off"), at, width, OFF, true);
    if plan != before {
        st.saved.plan = plan;
        st.plan_changed();
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use mcl_lists::schedule::Plan;

    use super::*;

    #[test]
    fn a_choice_comes_back_as_it_was_left() {
        let page = Page {
            weekday: 4,
            month_day: 15,
        };
        for n in 0..OFTEN.len() {
            assert_eq!(place(page.often(n)), n);
        }
        assert_eq!(page.often(2), Often::Weekly(4));
        assert_eq!(page.often(3), Often::Monthly(15));
        assert_eq!(Plan::default().often, Often::Never);
    }
}
