//! Options > Scheduling: when Windows would start a clean.
//!
//! The plan, the next times it gives, and the text of the task Windows' own Task Scheduler would
//! take ([`Plan::task`]). Nothing here makes the task: that changes the PC, and stays off until it
//! can be undone and was tried on every Windows version.
//!
//! The task belongs to the account that made it, runs while the person is signed in, and with no
//! more rights than they have: it starts the program at a fixed place with a fixed switch, and
//! what it cleans is what is ticked then.

use serde_json::{Map, Value, json};

use crate::exclude::{only, text};

/// The switch the task would start Mister Cleaner with. The app doesn't know it yet.
pub const SWITCH: &str = "--scheduled-clean";

/// How often.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Often {
    #[default]
    Never,
    Daily,
    /// On this day; 0 is Monday.
    Weekly(u8),
    /// On this day of the month, 1 to 28.
    Monthly(u8),
    /// On the month's last day, whichever it is.
    LastOfMonth,
}

/// The plan of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub often: Often,
    pub hour: u8,
    pub minute: u8,
    /// Also when a notebook runs on its battery.
    pub on_battery: bool,
    /// As soon as possible after a time the PC was off.
    pub catch_up: bool,
}

impl Default for Plan {
    fn default() -> Plan {
        Plan {
            often: Often::Never,
            hour: 12,
            minute: 0,
            on_battery: false,
            catch_up: true,
        }
    }
}

pub const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A time by the clock on the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct When {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

fn days_in(year: i32, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

impl When {
    /// The same time a day later.
    fn next_day(self) -> When {
        let mut w = self;
        w.day += 1;
        if w.day > days_in(w.year, w.month) {
            w.day = 1;
            w.month += 1;
        }
        if w.month > 12 {
            w.month = 1;
            w.year += 1;
        }
        w
    }

    /// 0 is Monday (Sakamoto's method).
    pub fn weekday(self) -> u8 {
        const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let y = if self.month < 3 {
            self.year - 1
        } else {
            self.year
        };
        let shift = SHIFT[usize::from(self.month.clamp(1, 12)) - 1];
        let sunday_first = y + y.div_euclid(4) - y.div_euclid(100)
            + y.div_euclid(400)
            + shift
            + i32::from(self.day);
        // Always 0 to 6.
        (sunday_first + 6).rem_euclid(7) as u8
    }

    /// "Friday, 25 December 2026, 12:00".
    pub fn says(self) -> String {
        let month = MONTHS[usize::from(self.month.clamp(1, 12)) - 1];
        format!(
            "{}, {} {month} {}, {:02}:{:02}",
            DAYS[usize::from(self.weekday())],
            self.day,
            self.year,
            self.hour,
            self.minute
        )
    }
}

impl Plan {
    /// As the settings have it. A plan that isn't understood, or only in part, is none: nothing
    /// starts by itself on a guess.
    pub fn read(value: &Value) -> Plan {
        value.as_object().and_then(Plan::from).unwrap_or_default()
    }

    /// Whether `value` is something [`Plan::read`] doesn't understand.
    pub fn is_unknown(value: &Value) -> bool {
        !value.is_null() && value.as_object().and_then(Plan::from).is_none()
    }

    fn from(o: &Map<String, Value>) -> Option<Plan> {
        if !only(
            o,
            &["often", "day", "hour", "minute", "on_battery", "catch_up"],
        ) {
            return None;
        }
        let number = |key: &str, most: u64| {
            let n = o.get(key)?.as_u64().filter(|n| *n <= most)?;
            u8::try_from(n).ok()
        };
        let often = match text(o, "often")? {
            "never" => Often::Never,
            "day" => Often::Daily,
            "week" => Often::Weekly(number("day", 6)?),
            "month" => Often::Monthly(number("day", 28).filter(|d| *d > 0)?),
            "month_end" => Often::LastOfMonth,
            _ => return None,
        };
        Some(Plan {
            often,
            hour: number("hour", 23)?,
            minute: number("minute", 59)?,
            on_battery: o.get("on_battery")?.as_bool()?,
            catch_up: o.get("catch_up")?.as_bool()?,
        })
    }

    pub fn write(&self) -> Value {
        let (often, day) = match self.often {
            Often::Never => ("never", None),
            Often::Daily => ("day", None),
            Often::Weekly(d) => ("week", Some(d)),
            Often::Monthly(d) => ("month", Some(d)),
            Often::LastOfMonth => ("month_end", None),
        };
        let mut out = json!({
            "often": often,
            "hour": self.hour,
            "minute": self.minute,
            "on_battery": self.on_battery,
            "catch_up": self.catch_up,
        });
        if let Some(day) = day {
            out["day"] = json!(day);
        }
        out
    }

    /// The next `n` times after `now`.
    pub fn next(&self, now: When, n: usize) -> Vec<When> {
        let mut at = When {
            hour: self.hour,
            minute: self.minute,
            ..now
        };
        let mut out = Vec::new();
        if self.often == Often::Never {
            return out;
        }
        // A month's day comes within 31 days.
        for _ in 0..=31 * n {
            if out.len() == n {
                break;
            }
            let on = match self.often {
                Often::Never => false,
                Often::Daily => true,
                Often::Weekly(day) => at.weekday() == day,
                Often::Monthly(day) => at.day == day,
                Often::LastOfMonth => at.day == days_in(at.year, at.month),
            };
            if on && at > now {
                out.push(at);
            }
            at = at.next_day();
        }
        out
    }

    /// The task in the form Windows 7 and later take it, for the program at `exe`, first at or after
    /// `now`. None when the plan is never.
    pub fn task(&self, exe: &str, now: When) -> Option<String> {
        let first = self.next(now, 1).into_iter().next()?;
        let every_month: String = MONTHS.iter().map(|m| format!("<{m} />")).collect();
        let month = |day: String| {
            format!(
                "<ScheduleByMonth><DaysOfMonth><Day>{day}</Day></DaysOfMonth>\
                 <Months>{every_month}</Months></ScheduleByMonth>"
            )
        };
        let by = match self.often {
            Often::Never => return None,
            Often::Daily => {
                "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>".to_owned()
            }
            Often::Weekly(day) => format!(
                "<ScheduleByWeek><DaysOfWeek><{} /></DaysOfWeek>\
                 <WeeksInterval>1</WeeksInterval></ScheduleByWeek>",
                DAYS.get(usize::from(day))?
            ),
            Often::Monthly(day) => month(day.to_string()),
            Often::LastOfMonth => month("Last".to_owned()),
        };
        let start = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:00",
            first.year, first.month, first.day, first.hour, first.minute
        );
        let (stop_on_battery, catch_up) = (!self.on_battery, self.catch_up);
        // The elements stand in the order the schema wants.
        Some(format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Starts Mister Cleaner to clean what is ticked in Custom Clean.</Description></RegistrationInfo>
<Triggers><CalendarTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled>{by}</CalendarTrigger></Triggers>
<Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>{stop_on_battery}</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>{stop_on_battery}</StopIfGoingOnBatteries><StartWhenAvailable>{catch_up}</StartWhenAvailable><Enabled>true</Enabled><WakeToRun>false</WakeToRun><ExecutionTimeLimit>PT2H</ExecutionTimeLimit></Settings>
<Actions Context="Author"><Exec><Command>{}</Command><Arguments>{SWITCH}</Arguments></Exec></Actions>
</Task>
"#,
            escaped(exe)
        ))
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
