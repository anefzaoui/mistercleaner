//! The ticks the person set on Custom Clean, kept between runs (`custom_ticks` in the settings,
//! #19): only those that differ from how the box starts, by the entry's id.
//!
//! Any program of the account can write that file, and an entry can change between two versions,
//! so a saved tick counts only for what it was given to: it has the entry's mark (what the page
//! said goes with it, and what it deletes: `mcl_cleaners::mark`), and never counts for an entry
//! nobody has read. Any other value is no tick, also where the box starts ticked. Whatever isn't
//! used stays in the file.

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
        let Row::Item { id, unread, .. } = row else {
            return false;
        };
        match self.list.get(id) {
            None => by_default(row),
            Some(word) => {
                let given_to = word.as_str().and_then(|word| word.strip_prefix(ON));
                !unread && given_to.is_some_and(|given_to| given_to == mark(row))
            }
        }
    }

    /// The person ticked or unticked `row`.
    pub fn set(&mut self, row: &Row, on: bool, mark: Mark) {
        let Row::Item { id, .. } = row else {
            return;
        };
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

    fn row(id: &str, default_on: bool, unread: bool) -> Row {
        Row::Item {
            id: id.into(),
            group: "Utilities".into(),
            label: "A label".into(),
            default_on,
            loses: unread.then(|| "It is gone.".into()),
            note: None,
            unread,
            defs: Vec::new(),
            icon: None,
        }
    }

    fn starts(list: &Object, row: Row, mark: &str) -> bool {
        Ticks::saved(list.clone()).starts(&[row], &|_| mark.to_owned())[0]
    }

    /// Ticked as `m`: it counts for that, and for nothing else; what isn't used isn't lost.
    #[test]
    fn a_saved_tick_counts_for_what_it_was_given_to() {
        let mut ticks = Ticks::default();
        ticks.set(&row("a", false, false), true, &|_| "m".into());
        let list = ticks.unsaved().expect("changed");
        assert_eq!(serde_json::json!(list), serde_json::json!({ "a": "on:m" }));
        assert!(starts(&list, row("a", false, false), "m"));
        assert!(!starts(&list, row("a", false, false), "n"));
        assert!(!starts(&list, row("a", false, false), ""));
        // Not even where it would start ticked by itself now.
        assert!(!starts(&list, row("a", true, false), "n"));
        assert!(!starts(&list, row("a", false, true), "m"), "nobody read it");
        assert!(!starts(&list, row("b", false, false), "m"), "another entry");
        assert_eq!(Ticks::saved(list.clone()).list, list);
        // Unticked is unticked, whatever it has become.
        let mut ticks = Ticks::default();
        ticks.set(&row("a", true, false), false, &|_| unreachable!());
        let list = ticks.unsaved().unwrap();
        assert_eq!(serde_json::json!(list), serde_json::json!({ "a": "off" }));
        assert!(!starts(&list, row("a", true, false), "m"));
    }

    /// Back to how it starts: nothing is saved, so a later default counts again.
    #[test]
    fn only_a_difference_is_saved() {
        for default_on in [false, true] {
            let row = row("a", default_on, false);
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
        for default_on in [false, true] {
            let rows: Vec<Row> = "abcdefghi"
                .chars()
                .map(|c| row(&c.to_string(), default_on, false))
                .collect();
            assert_eq!(ticks.starts(&rows, &|_| unreachable!()), [false; 9]);
        }
        ticks.set(&row("z", false, false), true, &|_| "m".into());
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
