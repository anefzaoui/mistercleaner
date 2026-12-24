//! The summary's four cards, in words: each with its number, what was looked at, and what
//! couldn't be. No score, and nothing sounds worse than it is: a number is a number, and a card
//! says "nothing" only when everything was looked at.

use crate::protection::{Kind, Protection, Standing};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    /// What browsers keep of the pages visited.
    Privacy,
    /// Leftover files of Windows and the programs.
    Space,
    /// What starts with Windows.
    Speed,
    /// Windows' protections.
    Security,
}

impl Topic {
    pub const ALL: [Topic; 4] = [Topic::Privacy, Topic::Space, Topic::Speed, Topic::Security];

    pub fn label(self) -> &'static str {
        match self {
            Topic::Privacy => "Privacy",
            Topic::Space => "Space",
            Topic::Speed => "Speed",
            Topic::Security => "Security",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub topic: Topic,
    /// The number, large; "?" when nothing could be looked at.
    pub number: String,
    /// What it counts, as the rest of its line.
    pub counts: String,
    /// What was looked at, in a sentence or two.
    pub looked: String,
    /// What couldn't be looked at, or has to be looked at by the person; none when there is
    /// nothing to add.
    pub note: Option<String>,
}

/// What Analyze found of a card's items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// The items looked at.
    pub items: usize,
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    /// Folders and files that had to be left out (no right to look, links).
    pub skipped: u64,
    /// It stopped before it was through.
    pub cut_short: bool,
    /// Items the person unticked on Custom Clean.
    pub unticked: usize,
    /// The installed programs couldn't be listed: only Windows' own items were looked at.
    pub no_programs: bool,
}

/// What the startup list told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Startup {
    pub on: usize,
    pub off: usize,
    /// Not known to be on or off.
    pub unknown: usize,
    /// The places that couldn't be read whole.
    pub unread: Vec<String>,
    /// Whose list it is: with another administrator's password, that account's.
    pub account: Option<String>,
}

/// What a check gave, or why it gave nothing.
pub type Looked<T> = Result<T, String>;

/// How a size is written ("35 MB").
pub type SizeText = fn(u64) -> String;

/// "1 file", "12,345 files".
pub fn count(n: u64, one: &str, many: &str) -> String {
    let digits = n.to_string();
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    format!("{s} {}", if n == 1 { one } else { many })
}

fn nothing(topic: Topic, why: &str) -> Card {
    Card {
        topic,
        number: "?".into(),
        counts: "not known".into(),
        looked: "This couldn't be looked at.".into(),
        note: Some(why.into()),
    }
}

/// The sentences there are, one after the other; none when there are none.
fn sentences(all: Vec<String>) -> Option<String> {
    (!all.is_empty()).then(|| all.join(" "))
}

/// The Privacy or the Space card.
pub fn files(topic: Topic, found: &Looked<Files>, size: SizeText) -> Card {
    let f = match found {
        Ok(f) => f,
        Err(why) => return nothing(topic, why),
    };
    let mut note = Vec::new();
    if f.cut_short {
        note.push("It stopped before it was through, so there may be more.".to_string());
    }
    if f.no_programs {
        note.push(
            "The installed programs couldn't be listed: only Windows' own items were looked at."
                .into(),
        );
    }
    if f.skipped > 0 {
        note.push(format!(
            "{} couldn't be looked at.",
            count(f.skipped, "place", "places")
        ));
    }
    if f.unticked > 0 {
        note.push(format!(
            "{} you unticked on Custom Clean {} left alone.",
            count(f.unticked as u64, "item", "items"),
            if f.unticked == 1 { "was" } else { "were" }
        ));
    }
    let whole = !f.cut_short && !f.no_programs && f.skipped == 0 && f.unticked == 0;
    let (number, counts) = match (f.files, f.registry) {
        // Nothing was looked at: that is never "nothing to clean".
        (0, 0) if f.items == 0 => ("?".to_string(), "not looked at".to_string()),
        (0, 0) if whole => ("0".into(), "files to clean".into()),
        (0, 0) => ("0".into(), "files in what was looked at".into()),
        (0, n) => (
            count(n, "", "").trim().to_string(),
            if n == 1 {
                "registry entry that is safe to clean".into()
            } else {
                "registry entries that are safe to clean".into()
            },
        ),
        (n, _) => (
            size(f.bytes),
            format!("in {} safe to clean", count(n, "file", "files")),
        ),
    };
    let items = format!(
        "{} ticked by default on Custom Clean",
        count(f.items as u64, "item", "items")
    );
    // The number is the files'; registry entries have no size and are told beside it.
    let beside = match f.registry {
        n if n > 0 && f.files > 0 => format!(
            " Also found: {} safe to clean.",
            count(n, "registry entry", "registry entries")
        ),
        _ => String::new(),
    };
    let looked = match topic {
        _ if f.items == 0 && f.unticked > 0 => {
            "Every item that is safe to look at is unticked on Custom Clean.".into()
        }
        Topic::Privacy if f.items == 0 => "No browser with safe items was found.".into(),
        Topic::Privacy => format!(
            "Copies of pages and pictures that browsers keep: {items}. Cookies, history and \
             passwords weren't looked at.{beside}"
        ),
        _ if f.items == 0 => "No safe items to look at were found.".into(),
        _ => format!(
            "Temporary files, caches and logs of Windows and your programs: {items}. What loses \
             something wasn't looked at.{beside}"
        ),
    };
    Card {
        topic,
        number,
        counts,
        looked,
        note: sentences(note),
    }
}

/// The Speed card.
pub fn speed(found: &Looked<Startup>) -> Card {
    let s = match found {
        Ok(s) => s,
        Err(why) => return nothing(Topic::Speed, why),
    };
    let mut note = Vec::new();
    if !s.unread.is_empty() {
        note.push(format!("Not read whole: {}.", s.unread.join(", ")));
    }
    if s.unknown > 0 {
        note.push(format!(
            "{} not known to be on or off.",
            count(s.unknown as u64, "more is", "more are")
        ));
    }
    // None that is surely on is "0" only when nothing was left out.
    let blind = s.on == 0 && (s.unknown > 0 || !s.unread.is_empty());
    let whose = match &s.account {
        Some(account) => format!(", for the account {account}"),
        None => String::new(),
    };
    let off = match s.off {
        0 => String::new(),
        n => format!(" {} switched off.", count(n as u64, "more is", "more are")),
    };
    Card {
        topic: Topic::Speed,
        number: if blind { "?".into() } else { s.on.to_string() },
        counts: match s.on {
            _ if blind => "not known".into(),
            1 => "program starts with Windows".into(),
            _ => "programs start with Windows".into(),
        },
        looked: format!(
            "The registry's Run keys and the Startup folders{whose}.{off} Scheduled tasks and services weren't looked at. Each \
             program can make a start longer; which ones you need, you know best."
        ),
        note: sentences(note),
    }
}

/// The Security card. Programs with updates have no part in its number: that check isn't built.
pub fn security(found: &[Protection]) -> Card {
    let number_of = |s| found.iter().filter(|p| p.standing == s).count();
    let (on, unknown) = (number_of(Standing::On), number_of(Standing::Unknown));
    let known = found.len() - unknown;
    let mut note: Vec<String> = found
        .iter()
        .filter(|p| p.standing == Standing::Attention)
        .map(|p| format!("{}: {}.", p.kind.label(), p.says))
        .collect();
    let untold: Vec<&str> = found
        .iter()
        .filter(|p| p.standing == Standing::Unknown)
        .map(|p| p.kind.label())
        .collect();
    if !untold.is_empty() {
        note.push(format!("Couldn't be checked: {}.", untold.join(", ")));
    }
    Card {
        topic: Topic::Security,
        number: if known == 0 {
            "?".into()
        } else {
            format!("{on} of {known}")
        },
        counts: match known {
            0 => "not known".into(),
            1 => "protection is on".into(),
            _ => "protections are on".into(),
        },
        looked: format!(
            "{}, as Windows reports them. {PROGRAM_UPDATES}",
            Kind::ALL.map(Kind::label).join(", ")
        ),
        note: sentences(note),
    }
}

/// The slot for programs with updates, until Software Updater (#24) gives its list.
pub const PROGRAM_UPDATES: &str = "Programs with updates: not built yet.";

#[cfg(test)]
mod tests {
    use super::*;

    fn size(n: u64) -> String {
        format!("{n} B")
    }

    fn found(f: Files) -> Card {
        files(Topic::Space, &Ok(f), size)
    }

    #[test]
    fn a_files_card_has_its_size_its_files_and_its_items() {
        let c = found(Files {
            items: 12,
            files: 4321,
            bytes: 99,
            ..Files::default()
        });
        assert_eq!(c.number, "99 B");
        assert_eq!(c.counts, "in 4,321 files safe to clean");
        assert!(c.looked.contains("12 items"));
        assert_eq!(c.note, None);
    }

    #[test]
    fn nothing_found_is_plain_only_when_everything_was_seen() {
        let all = Files {
            items: 3,
            ..Files::default()
        };
        let c = found(all.clone());
        assert_eq!((&*c.number, &*c.counts), ("0", "files to clean"));
        assert_eq!(c.note, None);
        for part in [
            Files {
                skipped: 1,
                ..all.clone()
            },
            Files {
                cut_short: true,
                ..all.clone()
            },
            Files {
                no_programs: true,
                ..all.clone()
            },
        ] {
            let c = found(part);
            assert_ne!(c.counts, "files to clean");
            assert!(c.note.is_some());
        }
        // Nothing looked at at all, and not because there was nothing.
        let c = found(Files {
            no_programs: true,
            ..Files::default()
        });
        assert_eq!(c.number, "?");
    }

    #[test]
    fn what_the_person_unticked_is_said() {
        let c = found(Files {
            unticked: 1,
            ..Files::default()
        });
        assert_eq!(
            c.note.unwrap(),
            "1 item you unticked on Custom Clean was left alone."
        );
    }

    /// Not looked at never reads as fine: neither with every item unticked, nor with some of them,
    /// nor where there was nothing safe to look at.
    #[test]
    fn what_wasnt_looked_at_never_reads_as_nothing_to_clean() {
        for topic in [Topic::Privacy, Topic::Space] {
            for (items, unticked) in [(0, 3), (0, 0), (2, 1)] {
                let f = Files {
                    items,
                    unticked,
                    ..Files::default()
                };
                let c = files(topic, &Ok(f), size);
                assert_ne!(c.counts, "files to clean", "{topic:?} {items} {unticked}");
                assert_eq!(c.number == "?", items == 0, "{topic:?} {items} {unticked}");
                // Items that were unticked are there: "none was found" would be untrue.
                let none = c.looked.contains("found");
                assert_eq!(none, items == 0 && unticked == 0, "{}", c.looked);
            }
        }
    }

    #[test]
    fn registry_entries_alone_are_counted_as_such() {
        let c = found(Files {
            items: 1,
            registry: 1200,
            ..Files::default()
        });
        assert_eq!(c.number, "1,200");
        assert!(c.counts.starts_with("registry entries"));
    }

    /// The rule of the page: a check that gave nothing has a question mark and its reason.
    #[test]
    fn a_check_that_couldnt_look_never_reads_as_fine() {
        let why = || "made up".to_string();
        for c in [
            files(Topic::Privacy, &Err(why()), size),
            files(Topic::Space, &Err(why()), size),
            speed(&Err(why())),
        ] {
            assert_eq!((&*c.number, &*c.counts), ("?", "not known"));
            assert_eq!(c.note.as_deref(), Some("made up"));
        }
        let c = speed(&Ok(Startup {
            unread: vec!["HKCU:Run".into()],
            ..Startup::default()
        }));
        assert_eq!(c.number, "?");
        let c = security(&Kind::ALL.map(Protection::unanswered));
        assert_eq!(c.number, "?");
        for kind in Kind::ALL {
            assert!(c.note.as_ref().unwrap().contains(kind.label()));
        }
    }

    #[test]
    fn the_startup_card_counts_what_is_on() {
        let c = speed(&Ok(Startup {
            on: 1,
            off: 2,
            ..Startup::default()
        }));
        assert_eq!(
            (&*c.number, &*c.counts),
            ("1", "program starts with Windows")
        );
        assert!(c.looked.contains("2 more are switched off."));
        let theirs = speed(&Ok(Startup {
            on: 1,
            account: Some("someone".into()),
            ..Startup::default()
        }));
        assert!(theirs.looked.contains("for the account someone."));
        assert_eq!(c.note, None);
        let c = speed(&Ok(Startup::default()));
        assert_eq!(
            (&*c.number, &*c.counts),
            ("0", "programs start with Windows")
        );
        let c = speed(&Ok(Startup {
            on: 4,
            unknown: 1,
            ..Startup::default()
        }));
        assert_eq!(c.note.unwrap(), "1 more is not known to be on or off.");
    }

    /// "0 start" is said only when every place was read and every entry's state is known.
    #[test]
    fn no_program_starts_only_when_that_is_known() {
        let unread = || vec!["HKLM:Run".to_string()];
        for (off, unknown, unread) in [
            (2, 0, unread()),
            (0, 3, vec![]),
            (2, 1, vec![]),
            (0, 0, unread()),
        ] {
            let s = Startup {
                off,
                unknown,
                unread,
                ..Startup::default()
            };
            let c = speed(&Ok(s.clone()));
            assert_eq!((&*c.number, &*c.counts), ("?", "not known"), "{s:?}");
            assert!(c.note.is_some());
        }
        let c = speed(&Ok(Startup {
            off: 2,
            ..Startup::default()
        }));
        assert_eq!(c.number, "0");
        assert!(c.looked.contains("tasks and services weren't looked at"));
    }

    #[test]
    fn registry_entries_beside_files_are_counted_too() {
        let c = found(Files {
            items: 2,
            files: 3,
            registry: 6,
            ..Files::default()
        });
        assert!(c.counts.starts_with("in 3 files"));
        assert!(c.looked.contains("6 registry entries"), "{}", c.looked);
    }

    fn protection(kind: Kind, standing: Standing) -> Protection {
        Protection {
            standing,
            says: "made up".into(),
            ..Protection::unanswered(kind)
        }
    }

    /// One that couldn't be checked is in neither number: "3 of 3", never "4 of 4" or "3 of 4".
    #[test]
    fn the_security_card_counts_only_what_windows_told() {
        use Standing::*;
        let all = |s: [Standing; 4]| {
            let mut kinds = Kind::ALL.iter();
            security(&s.map(|s| protection(*kinds.next().unwrap(), s)))
        };
        let c = all([On; 4]);
        assert_eq!((&*c.number, &c.note), ("4 of 4", &None));
        let c = all([On, On, On, Unknown]);
        assert_eq!(c.number, "3 of 3");
        assert_eq!(
            c.note.unwrap(),
            "Couldn't be checked: User Account Control."
        );
        let c = all([On, Attention, On, Unknown]);
        assert_eq!(c.number, "2 of 3");
        assert!(c.note.unwrap().starts_with("Firewall: made up."));
    }

    #[test]
    fn programs_with_updates_say_they_arent_built() {
        let c = security(&Kind::ALL.map(|k| protection(k, Standing::On)));
        assert!(c.looked.ends_with("not built yet."));
    }
}
