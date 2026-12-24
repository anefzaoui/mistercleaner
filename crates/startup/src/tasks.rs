//! Scheduled tasks, from what Task Scheduler gives: each task's path, its switch and its
//! definition, the documented XML ("Task Scheduler Schema"), read here and not by its COM objects,
//! so a test can hold any definition.

use roxmltree::{Document, Node};

use crate::{Listed, Row, Rule, Runs};

/// The longest definition read, in bytes. Real ones have a few KiB.
pub const MOST_XML: usize = 1 << 20;

/// The most tasks read.
pub const MOST_TASKS: usize = 5000;

/// A task as Task Scheduler gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    /// Its folder and name: `\Example\Update`.
    pub path: String,
    /// Its switch, when Windows tells it.
    pub enabled: Option<bool>,
    /// Its definition; none when Windows refused or failed.
    pub xml: Option<String>,
}

/// What Task Scheduler gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub tasks: Vec<Given>,
    /// The folders that Windows didn't let be read, by their path.
    pub refused: Vec<String>,
    /// Tasks that are there, but that Windows gave nothing of.
    pub nameless: usize,
    /// There are more than [`MOST_TASKS`].
    pub cut: bool,
    /// Asked without an administrator's rights: Windows leaves out the tasks this account may not
    /// see, without a word.
    pub only_allowed: bool,
}

/// What finds a class's file.
pub trait Classes {
    fn file(&self, class: &str) -> Runs;
}

/// The rows of `found`.
pub fn list(found: Found, classes: &dyn Classes) -> Listed {
    let mut notes = Vec::new();
    if found.nameless > 0 {
        notes.push(match found.nameless {
            1 => "1 task couldn't be read.".into(),
            n => format!("{n} tasks couldn't be read."),
        });
    }
    if found.only_allowed {
        notes.push("Tasks that only administrators may see aren't here.".into());
    }
    let rows = found.tasks.iter().map(|t| row(t, classes)).collect();
    Listed {
        rows,
        unread: found.refused,
        cut: found.cut,
        notes,
    }
    .finish()
}

fn row(given: &Given, classes: &dyn Classes) -> Row {
    let (folder, name) = given.path.rsplit_once('\\').unwrap_or(("", &given.path));
    let rule = Rule::Task {
        in_windows_folder: in_windows_folder(folder),
    };
    let mut row = Row::new(given.path.to_lowercase(), name.into(), rule);
    row.on = given.enabled;
    row.notes.push(if folder.is_empty() {
        "In Task Scheduler's main folder.".into()
    } else {
        format!("In Task Scheduler's folder {folder}.")
    });
    let Some(xml) = &given.xml else {
        row.starts = "Unknown".into();
        row.runs = vec![Runs::Nothing("Windows didn't give this task")];
        return row;
    };
    let Some(read) = definition(xml, classes) else {
        row.starts = "Unknown".into();
        row.runs = vec![Runs::Nothing("damaged, couldn't be read")];
        return row;
    };
    row.on = given.enabled.or(read.enabled);
    row.starts = read.starts;
    if read.hidden {
        row.notes
            .push("Its maker marked it as hidden in Task Scheduler.".into());
    }
    if read.runs.len() > 1 {
        row.notes
            .push(format!("It starts {} things.", read.runs.len()));
    }
    row.runs = read.runs;
    row.given = Some(read.given);
    row
}

/// Whether a task's folder is the one Windows keeps its own in, or below it.
fn in_windows_folder(folder: &str) -> bool {
    let folder = format!("{}\\", folder.to_lowercase());
    folder.starts_with(r"\microsoft\windows\")
}

/// What a definition says.
#[derive(Debug, PartialEq, Eq)]
struct Definition {
    enabled: Option<bool>,
    hidden: bool,
    starts: String,
    /// Never empty.
    runs: Vec<Runs>,
    /// The data its classes are handed, and the folders its programs are started in.
    given: Vec<String>,
}

fn child<'a, 'i>(of: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    of.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

/// The text in the element `name` of `of`; none when it isn't there or empty.
fn text<'a>(of: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(of, name)?
        .text()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// An XML yes or no.
fn yes(s: &str) -> Option<bool> {
    match s {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// None: it isn't a task's definition.
fn definition(xml: &str, classes: &dyn Classes) -> Option<Definition> {
    if xml.len() > MOST_XML {
        return None;
    }
    let xml = xml.trim_start_matches('\u{feff}').trim_end_matches('\0');
    let doc = Document::parse(xml).ok()?;
    let task = doc.root_element();
    if task.tag_name().name() != "Task" {
        return None;
    }
    let settings = child(task, "Settings");
    let setting = |name| settings.and_then(|s| text(s, name));
    let actions: Vec<Node> = child(task, "Actions")
        .into_iter()
        .flat_map(|a| a.children())
        .filter(Node::is_element)
        .collect();
    let given = actions
        .iter()
        .flat_map(|a| [text(*a, "Data"), text(*a, "WorkingDirectory")])
        .flatten()
        .map(Into::into)
        .collect();
    let mut runs: Vec<Runs> = actions.into_iter().map(|a| action(a, classes)).collect();
    if runs.is_empty() {
        runs.push(Runs::Nothing("starts nothing"));
    }
    Some(Definition {
        // Without the element a task is on.
        enabled: setting("Enabled").map_or(Some(true), yes),
        hidden: setting("Hidden").and_then(yes) == Some(true),
        starts: triggers(child(task, "Triggers")),
        runs,
        given,
    })
}

fn action(of: Node, classes: &dyn Classes) -> Runs {
    match of.tag_name().name() {
        "Exec" => match text(of, "Command") {
            Some(command) => Runs::Program {
                path: command.trim_matches('"').trim().into(),
                arguments: text(of, "Arguments").unwrap_or_default().into(),
            },
            None => Runs::Nothing("names no file"),
        },
        "ComHandler" => match text(of, "ClassId") {
            Some(class) => classes.file(class),
            None => Runs::Nothing("names no file"),
        },
        // Windows 7's; later ones no longer do it.
        "SendEmail" => Runs::Nothing("sends an e-mail"),
        "ShowMessage" => Runs::Nothing("shows a message"),
        _ => Runs::Nothing("of a kind that isn't known"),
    }
}

/// All that starts a task, in words, each once.
fn triggers(of: Option<Node>) -> String {
    let all: Vec<Node> = of
        .into_iter()
        .flat_map(|t| t.children())
        .filter(Node::is_element)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for t in &all {
        if text(*t, "Enabled").and_then(yes) == Some(false) {
            continue;
        }
        let words = trigger(*t);
        if !out.contains(&words) {
            out.push(words);
        }
    }
    match (all.len(), out.len()) {
        (0, _) => "Only when it is asked for".into(),
        (_, 0) => "Nothing: its triggers are switched off".into(),
        _ => out.join("; "),
    }
}

fn trigger(t: Node) -> String {
    let mut s = match t.tag_name().name() {
        "BootTrigger" => "When Windows starts".to_string(),
        "LogonTrigger" if text(t, "UserId").is_some() => "When one account signs in".into(),
        "LogonTrigger" => "When anyone signs in".into(),
        "IdleTrigger" => "When the PC is idle".into(),
        "EventTrigger" => "When Windows logs an event".into(),
        "RegistrationTrigger" => "When it is set up or changed".into(),
        "SessionStateChangeTrigger" => match text(t, "StateChange") {
            Some("SessionLock") => "When the PC is locked",
            Some("SessionUnlock") => "When the PC is unlocked",
            Some("ConsoleConnect" | "RemoteConnect") => "When someone connects to a session",
            Some("ConsoleDisconnect" | "RemoteDisconnect") => {
                "When someone disconnects from a session"
            }
            _ => "When a session changes",
        }
        .into(),
        "TimeTrigger" => match when(t) {
            Some((date, time)) => format!("Once, on {date} at {time}"),
            None => "Once".into(),
        },
        "CalendarTrigger" => {
            let mut s = calendar(t).to_string();
            if let Some((_, time)) = when(t) {
                s += &format!(" at {time}");
            }
            s
        }
        // Windows' own signals, and kinds that newer ones may add.
        _ => "On a signal of Windows".into(),
    };
    if let Some(every) = child(t, "Repetition")
        .and_then(|r| text(r, "Interval"))
        .and_then(duration)
    {
        s += &format!(", again every {every}");
    }
    s
}

/// A trigger's start: its date and time of day, as written (`2026-01-31T03:00:00`).
fn when<'a>(t: Node<'a, '_>) -> Option<(&'a str, &'a str)> {
    let (date, time) = text(t, "StartBoundary")?.split_once('T')?;
    let time = time.get(..5)?;
    let shaped = |s: &str, like: &str| {
        s.len() == like.len()
            && s.bytes().zip(like.bytes()).all(|(c, l)| match l {
                b'0' => c.is_ascii_digit(),
                l => c == l,
            })
    };
    (shaped(date, "0000-00-00") && shaped(time, "00:00")).then_some((date, time))
}

fn calendar(t: Node) -> String {
    let every = |of: &str, count: &str, one: &str, many: &str| {
        let n = child(t, of).map(|s| text(s, count).unwrap_or("1"))?;
        Some(match n.parse::<u32>() {
            Ok(1) => one.to_string(),
            Ok(n) => format!("Every {n} {many}"),
            Err(_) => one.to_string(),
        })
    };
    every("ScheduleByDay", "DaysInterval", "Every day", "days")
        .or_else(|| every("ScheduleByWeek", "WeeksInterval", "Every week", "weeks"))
        .unwrap_or_else(|| {
            let monthly = ["ScheduleByMonth", "ScheduleByMonthDayOfWeek"];
            if monthly.iter().any(|m| child(t, m).is_some()) {
                "In some months".into()
            } else {
                "By a calendar".into()
            }
        })
}

/// `PT1H30M` in words; none for nothing, or for what isn't a duration.
fn duration(s: &str) -> Option<String> {
    let (days, time) = s
        .strip_prefix('P')?
        .split_once('T')
        .unwrap_or((&s[1..], ""));
    let mut out = Vec::new();
    for (mut part, units) in [
        (days, &[('Y', "year"), ('M', "month"), ('D', "day")][..]),
        (time, &[('H', "hour"), ('M', "minute"), ('S', "second")][..]),
    ] {
        for (mark, unit) in units {
            let Some((n, rest)) = part.split_once(*mark) else {
                continue;
            };
            part = rest;
            match n.parse::<u32>().ok()? {
                0 => {}
                1 => out.push(unit.to_string()),
                n => out.push(format!("{n} {unit}s")),
            }
        }
        if !part.is_empty() {
            return None;
        }
    }
    // "every hour", but "every 1 day 1 hour" when there are more parts.
    match out.len() {
        0 => None,
        1 => out.pop(),
        _ => Some(
            out.iter()
                .map(|p| match p.starts_with(|c: char| c.is_ascii_digit()) {
                    true => p.clone(),
                    false => format!("1 {p}"),
                })
                .collect::<Vec<_>>()
                .join(" "),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MadeUp;
    impl Classes for MadeUp {
        fn file(&self, class: &str) -> Runs {
            Runs::Library(format!("class {class}"))
        }
    }

    /// A definition as Task Scheduler writes it.
    fn xml(triggers: &str, settings: &str, actions: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Example Ltd</Author></RegistrationInfo>
  <Triggers>{triggers}</Triggers>
  <Settings>{settings}</Settings>
  <Actions Context="Author">{actions}</Actions>
</Task>"#
        )
    }

    fn given(path: &str, xml: String) -> Given {
        Given {
            path: path.into(),
            enabled: Some(true),
            xml: Some(xml),
        }
    }

    fn one(task: Given) -> Row {
        let found = Found {
            tasks: vec![task],
            ..Found::default()
        };
        list(found, &MadeUp).rows.remove(0)
    }

    fn starts(triggers: &str) -> String {
        one(given(r"\a", xml(triggers, "", ""))).starts
    }

    #[test]
    fn a_task_says_what_it_starts_and_when() {
        let row = one(given(
            r"\Example\Update",
            xml(
                "<LogonTrigger><Enabled>true</Enabled></LogonTrigger>",
                "<Enabled>true</Enabled><Hidden>true</Hidden>",
                r#"<Exec><Command>"%ProgramFiles%\Example\up.exe"</Command><Arguments>/quiet &amp; /x</Arguments></Exec>
                   <ComHandler><ClassId>{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}</ClassId></ComHandler>"#,
            ),
        ));
        assert_eq!((row.name.as_str(), row.on), ("Update", Some(true)));
        assert_eq!(row.starts, "When anyone signs in");
        assert_eq!(
            row.runs,
            [
                Runs::Program {
                    path: r"%ProgramFiles%\Example\up.exe".into(),
                    arguments: "/quiet & /x".into()
                },
                Runs::Library("class {0F87369F-A4E5-4CFC-BD3E-73E6154572DD}".into()),
            ]
        );
        assert_eq!(
            row.notes,
            [
                r"In Task Scheduler's folder \Example.",
                "Its maker marked it as hidden in Task Scheduler.",
                "It starts 2 things."
            ]
        );
    }

    /// A class is handed the task's data: what it does may be written there.
    #[test]
    fn the_data_for_a_class_is_handed_on() {
        let action =
            r"<ComHandler><ClassId>x</ClassId><Data><![CDATA[C:\App\a.dll]]></Data></ComHandler>";
        let row = one(given(r"\a", xml("", "", action)));
        assert_eq!(row.given, Some(vec![r"C:\App\a.dll".into()]));
    }

    /// A bare name among the arguments is looked for in the folder the program is started in.
    #[test]
    fn a_programs_working_folder_is_handed_on() {
        let action = concat!(
            "<Exec><Command>a.exe</Command><Arguments>a.dll</Arguments>",
            r"<WorkingDirectory>C:\App</WorkingDirectory></Exec>"
        );
        let row = one(given(r"\a", xml("", "", action)));
        assert_eq!(row.given, Some(vec![r"C:\App".into()]));
    }

    #[test]
    fn a_broken_task_stays_in_the_list_and_says_so() {
        let cut = xml("", "", "").replace("</Task>", "");
        for bad in ["", "no xml", &cut, "<Other/>", &"x".repeat(MOST_XML + 1)] {
            let row = one(given(r"\Broken", bad.into()));
            assert_eq!(row.runs, [Runs::Nothing("damaged, couldn't be read")]);
            assert_eq!((row.starts.as_str(), row.on), ("Unknown", Some(true)));
        }
        let mut refused = given(r"\Closed", String::new());
        (refused.xml, refused.enabled) = (None, None);
        let row = one(refused);
        assert_eq!(row.runs, [Runs::Nothing("Windows didn't give this task")]);
        assert_eq!(row.on, None);
    }

    /// A definition can't make the reader grow without end: entities of its own aren't taken.
    #[test]
    fn a_definition_with_entities_of_its_own_is_damaged() {
        let xml = r#"<!DOCTYPE Task [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;">]>
            <Task><Settings><Hidden>&b;</Hidden></Settings></Task>"#;
        let row = one(given(r"\x", xml.into()));
        assert_eq!(row.runs, [Runs::Nothing("damaged, couldn't be read")]);
    }

    #[test]
    fn what_wasnt_given_is_said_of_the_list() {
        let found = Found {
            refused: vec![r"\Locked".into()],
            nameless: 2,
            only_allowed: true,
            ..Found::default()
        };
        let listed = list(found, &MadeUp);
        assert_eq!(listed.unread, [r"\Locked"]);
        assert_eq!(
            listed.notes,
            [
                "2 tasks couldn't be read.",
                "Tasks that only administrators may see aren't here."
            ]
        );
    }

    #[test]
    fn the_switch_is_windows_answer_then_the_definitions() {
        for (told, setting, want) in [
            (Some(false), "", Some(false)),
            (Some(true), "<Enabled>false</Enabled>", Some(true)),
            (None, "<Enabled>false</Enabled>", Some(false)),
            (None, "", Some(true)),
            (None, "<Enabled>perhaps</Enabled>", None),
        ] {
            let mut t = given(r"\a", xml("", setting, ""));
            t.enabled = told;
            assert_eq!(one(t).on, want, "{told:?} {setting}");
        }
    }

    #[test]
    fn triggers_in_words() {
        let at = "<StartBoundary>2026-01-31T03:05:00+01:00</StartBoundary>";
        let days = |n| {
            format!(
                "<CalendarTrigger>{at}<ScheduleByDay><DaysInterval>{n}</DaysInterval></ScheduleByDay></CalendarTrigger>"
            )
        };
        let hourly = "<Repetition><Interval>PT1H</Interval></Repetition>";
        for (triggers, want) in [
            (String::new(), "Only when it is asked for"),
            ("<BootTrigger/>".into(), "When Windows starts"),
            (
                r"<LogonTrigger><UserId>PC\someone</UserId></LogonTrigger>".into(),
                "When one account signs in",
            ),
            (days(1), "Every day at 03:05"),
            (days(3), "Every 3 days at 03:05"),
            (
                "<CalendarTrigger><ScheduleByWeek/></CalendarTrigger>".into(),
                "Every week",
            ),
            (
                "<CalendarTrigger><ScheduleByMonth/></CalendarTrigger>".into(),
                "In some months",
            ),
            (
                format!("<TimeTrigger>{hourly}{at}</TimeTrigger>"),
                "Once, on 2026-01-31 at 03:05, again every hour",
            ),
            (
                "<TimeTrigger><StartBoundary>soon</StartBoundary></TimeTrigger>".into(),
                "Once",
            ),
            (
                "<TimeTrigger><StartBoundary>é026-01-31Té3:05</StartBoundary></TimeTrigger>".into(),
                "Once",
            ),
            (
                "<SessionStateChangeTrigger><StateChange>SessionUnlock</StateChange></SessionStateChangeTrigger>".into(),
                "When the PC is unlocked",
            ),
            (
                "<WnfStateChangeTrigger/><IdleTrigger/><WnfStateChangeTrigger/>".into(),
                "On a signal of Windows; When the PC is idle",
            ),
            (
                "<BootTrigger><Enabled>false</Enabled></BootTrigger>".into(),
                "Nothing: its triggers are switched off",
            ),
        ] {
            assert_eq!(starts(&triggers), want, "{triggers}");
        }
    }

    #[test]
    fn durations_in_words() {
        for (s, want) in [
            ("PT1H", Some("hour")),
            ("PT10M", Some("10 minutes")),
            ("P1DT12H", Some("1 day 12 hours")),
            ("P1M", Some("month")),
            ("PT0S", None),
            ("P", None),
            ("PT", None),
            ("1H", None),
            ("PT1X", None),
            ("PT99999999999M", None),
            ("", None),
            ("Pé", None),
        ] {
            assert_eq!(duration(s).as_deref(), want, "{s}");
        }
    }

    /// The folder's own name, not one that starts like it.
    #[test]
    fn windows_own_folder_is_that_one_only() {
        for (path, want) in [
            (r"\Microsoft\Windows\Defrag\ScheduledDefrag", true),
            (r"\MICROSOFT\windows\Task", true),
            (r"\Microsoft\Windows", false),
            (r"\Microsoft\WindowsUpdater\Task", false),
            (r"\Microsoft\Office\Task", false),
            (r"\Task", false),
            ("Task", false),
        ] {
            let row = one(given(path, xml("", "", "")));
            let in_windows_folder = want;
            assert_eq!(row.rule, Rule::Task { in_windows_folder }, "{path}");
        }
    }

    #[test]
    fn a_task_without_an_action_or_with_an_odd_one() {
        for (actions, want) in [
            ("", "starts nothing"),
            ("<Exec/>", "names no file"),
            ("<ComHandler/>", "names no file"),
            ("<ShowMessage/>", "shows a message"),
            ("<SendEmail/>", "sends an e-mail"),
            ("<Later/>", "of a kind that isn't known"),
        ] {
            let row = one(given(r"\a", xml("", "", actions)));
            assert_eq!(row.runs, [Runs::Nothing(want)], "{actions}");
        }
    }
}
