//! The ticks the person set on Custom Clean, kept between runs (`custom_ticks` in the settings,
//! #19): only those that differ from how the box starts, by the entry's id.
//!
//! Any program of the account can write that file, and an entry can change between two versions,
//! so a saved tick counts only for what it was given to: it has the entry's mark (what the page
//! said goes with it, and what it deletes: `mcl_cleaners::mark`). Another mark counts for a safe
//! entry only, which deletes what comes back by itself: an update of the definitions doesn't untick
//! it. For an entry nobody has read no tick counts. Any other value is no tick, also where the box
//! starts ticked. An entry that isn't built yet ([`Row::built`]) is never ticked, and takes no
//! tick; one saved for it waits. Whatever isn't used stays in the file.

use mcl_cleaners::mark::{NOTHING, is_mark};
use mcl_settings::Object;

use super::catalog::Row;

/// Not ticked.
const OFF: &str = "off";
/// Ticked; the entry's mark follows.
const ON: &str = "on:";

/// Gives a row's mark ([`super::catalog::mark`]). Asked only where a tick needs it, as it may have
/// to read the definitions first.
pub type Mark<'a> = &'a dyn Fn(&Row) -> String;

#[derive(Default)]
pub struct Ticks {
    list: Object,
    changed: bool,
}

impl Ticks {
    /// As an earlier run saved them.
    pub fn saved(list: Object) -> Ticks {
        Ticks {
            list,
            changed: false,
        }
    }

    /// Whether each of `rows` starts ticked; never a group.
    pub fn starts(&self, rows: &[Row], mark: Mark) -> Vec<bool> {
        rows.iter().map(|row| self.on(row, mark)).collect()
    }

    fn on(&self, row: &Row, mark: Mark) -> bool {
        let Row::Item {
            id, unread, loses, ..
        } = row
        else {
            return false;
        };
        let word = self.list.get(id);
        // Asked only of what may be ticked: the answer is in the definitions.
        if (word.is_none() && !by_default(row)) || !row.built() {
            return false;
        }
        let Some(word) = word else {
            return true;
        };
        match word.as_str().and_then(|word| word.strip_prefix(ON)) {
            _ if *unread => false,
            // Ticked while it did nothing: it counts now that it does something, but never for a
            // loss, which nobody could agree to then.
            Some(NOTHING) => loses.is_none(),
            Some(given_to) if is_mark(given_to) => loses.is_none() || given_to == mark(row),
            _ => false,
        }
    }

    /// The person ticked or unticked `row`; nothing for one that isn't built yet.
    pub fn set(&mut self, row: &Row, on: bool, mark: Mark) {
        let Row::Item { id, .. } = row else {
            return;
        };
        if !row.built() {
            return;
        }
        if on == by_default(row) {
            self.list.remove(id);
        } else {
            let word = if on {
                format!("{ON}{}", mark(row))
            } else {
                OFF.to_owned()
            };
            self.list.insert(id.clone(), word.into());
        }
        self.changed = true;
    }

    /// The list, when it changed since the last call.
    pub fn unsaved(&mut self) -> Option<Object> {
        std::mem::take(&mut self.changed).then(|| self.list.clone())
    }
}

/// What may be used of the ticks of an earlier copy of the settings, taken because the file is
/// damaged or gone: the person may have taken any of them away since, so only what was unticked
/// counts. A value not understood was no tick, and stays none.
pub fn of_an_earlier_copy(list: &Object) -> Object {
    list.iter()
        .filter(|(_, word)| !word.as_str().is_some_and(|word| word.starts_with(ON)))
        .map(|(id, _)| (id.clone(), OFF.into()))
        .collect()
}

/// How a box starts for who never touched it. One nobody has read never starts ticked: the
/// definitions are sorted so (`mcl_cleaners::kinds`).
fn by_default(row: &Row) -> bool {
    matches!(
        row,
        Row::Item {
            default_on: true,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleaning::Kind;

    /// An entry in some version.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Is {
        Safe,
        /// Safe, and it starts ticked.
        On,
        Loses,
        Unread,
    }

    fn row(id: &str, is: Is) -> Row {
        Row::Item {
            id: id.into(),
            group: "Utilities".into(),
            label: "A label".into(),
            default_on: is == Is::On,
            loses: matches!(is, Is::Loses | Is::Unread).then(|| "It is gone.".into()),
            note: None,
            unread: is == Is::Unread,
            defs: vec!["a definition".into()],
            reach: mcl_cleaners::reach::Reach::Whole,
            icon: None,
        }
    }

    const M: &str = "0123456789abcdef";
    const N: &str = "fedcba9876543210";

    /// What a saved word gives, by what the entry is now and by its mark now.
    #[test]
    fn a_saved_tick_counts_for_what_it_was_given_to() {
        use Is::*;
        let on = |mark: &str| format!("on:{mark}");
        // Saved; the mark now; then for safe, safe and on by default, a loss, unread.
        for (saved, now, wanted) in [
            (on(M), M, [true, true, true, false]),
            // Its rules or its sentence changed: a safe one keeps its tick, a loss doesn't.
            (on(M), N, [true, true, false, false]),
            // Given while it did nothing: a safe one is ticked, a loss nobody agreed to isn't.
            (on(NOTHING), M, [true, true, false, false]),
            ("off".into(), M, [false; 4]),
            ("off".into(), N, [false; 4]),
            // Not a word of ours.
            (on("m"), M, [false; 4]),
            (on(""), M, [false; 4]),
            (on(&M.to_uppercase()), M, [false; 4]),
            (M.into(), M, [false; 4]),
        ] {
            let list = serde_json::json!({ "a": saved });
            let list = list.as_object().unwrap();
            let ticks = Ticks::saved(list.clone());
            let got = [Safe, On, Loses, Unread]
                .map(|is| ticks.starts(&[row("a", is)], &|_| now.to_owned())[0]);
            assert_eq!(got, wanted, "{saved} when it is {now}");
            // Another entry isn't touched, and what isn't used isn't lost.
            assert!(!ticks.starts(&[row("b", Safe)], &|_| now.to_owned())[0]);
            assert_eq!(ticks.list, *list);
        }
    }

    /// What a click saves.
    #[test]
    fn a_click_saves_what_the_tick_is_for() {
        for (is, on, wanted) in [
            (Is::Safe, true, Some(format!("on:{M}"))),
            (Is::Loses, true, Some(format!("on:{M}"))),
            (Is::On, false, Some("off".into())),
            (Is::On, true, None),
            (Is::Loses, false, None),
        ] {
            let mut ticks = Ticks::default();
            ticks.set(&row("a", is), on, &|_| M.into());
            let saved = ticks.unsaved().expect("changed");
            let word = saved.get("a").and_then(|w| w.as_str().map(str::to_owned));
            assert_eq!(word, wanted, "{is:?} {on}");
        }
    }

    /// An entry that isn't built yet is never ticked and takes no tick; the one saved for it stays
    /// as it is, and is there again once the entry is built.
    #[test]
    fn a_tick_on_what_is_not_built_waits() {
        for is in [Is::Safe, Is::On, Is::Loses] {
            let built = row("a", is);
            let mut unbuilt = built.clone();
            if let Row::Item { reach, .. } = &mut unbuilt {
                *reach = mcl_cleaners::reach::Reach::MainJobStays;
            }
            for word in [
                None,
                Some("off".to_owned()),
                Some(format!("{ON}{M}")),
                Some(format!("{ON}{NOTHING}")),
            ] {
                let mut list = Object::new();
                if let Some(word) = &word {
                    list.insert("a".into(), word.clone().into());
                }
                let mut ticks = Ticks::saved(list.clone());
                let starts = ticks.starts(std::slice::from_ref(&unbuilt), &|_| unreachable!());
                assert_eq!(starts, [false], "{is:?} {word:?}");
                for on in [true, false] {
                    ticks.set(&unbuilt, on, &|_| unreachable!());
                }
                assert_eq!(ticks.unsaved(), None, "{is:?} {word:?}");
                assert_eq!(ticks.list, list, "{is:?} {word:?}");
                let wanted = match word.as_deref() {
                    None => is == Is::On,
                    Some(OFF) => false,
                    Some(word) => is != Is::Loses || word.ends_with(M),
                };
                let starts = ticks.starts(std::slice::from_ref(&built), &|_| M.into());
                assert_eq!(starts, [wanted], "{is:?} {word:?}, built");
            }
        }
    }

    /// Back to how it starts: nothing is saved, so a later default counts again.
    #[test]
    fn only_a_difference_is_saved() {
        for is in [Is::Safe, Is::On] {
            let default_on = is == Is::On;
            let row = row("a", is);
            let mut ticks = Ticks::default();
            assert_eq!(ticks.unsaved(), None);
            for on in [true, false, true, false, default_on] {
                ticks.set(&row, on, &|_| "m".into());
                let saved = ticks.unsaved().expect("changed");
                assert_eq!(saved.is_empty(), on == default_on, "{default_on} {on}");
                assert_eq!(ticks.unsaved(), None, "once");
            }
        }
        // A heading has no tick.
        let heading = Row::Group {
            name: "a".into(),
            kind: Kind::Utilities,
            icon: None,
        };
        let mut ticks = Ticks::default();
        ticks.set(&heading, true, &|_| unreachable!());
        assert_eq!(ticks.unsaved(), None);
    }

    /// Words, types and ids that aren't ours tick nothing, and stay. The definitions aren't read
    /// for them.
    #[test]
    fn what_is_not_known_ticks_nothing_and_stays() {
        let list = serde_json::json!({
            "a": true, "b": 1, "c": ["on:m"], "d": { "on": "on:m" }, "e": null, "f": "ON:m",
            "g": "on", "h": "", "i": "x".repeat(100_000), "of later": "on:m",
            "\u{0}\u{1b}[2J\u{202e}": "on:m", "": "on:m",
        });
        let list = list.as_object().unwrap().clone();
        let mut ticks = Ticks::saved(list.clone());
        for is in [Is::Safe, Is::On, Is::Loses] {
            let rows: Vec<Row> = "abcdefghi"
                .chars()
                .map(|c| row(&c.to_string(), is))
                .collect();
            assert_eq!(ticks.starts(&rows, &|_| unreachable!()), [false; 9]);
        }
        ticks.set(&row("z", Is::Safe), true, &|_| "m".into());
        let mut wanted = list;
        wanted.insert("z".into(), "on:m".into());
        assert_eq!(ticks.unsaved(), Some(wanted));
    }

    #[test]
    fn an_earlier_copy_gives_no_tick() {
        let list = serde_json::json!({ "a": "on:m", "b": "off", "c": "of later", "d": 1 });
        let left = of_an_earlier_copy(list.as_object().unwrap());
        let wanted = serde_json::json!({ "b": "off", "c": "off", "d": "off" });
        assert_eq!(serde_json::json!(left), wanted);
    }
}
