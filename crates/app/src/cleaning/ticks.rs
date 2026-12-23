//! The ticks the person set on Custom Clean, kept between runs (`custom_ticks` in the settings,
//! #19): only those that differ from how the box starts, by the entry's id.
//!
//! Any program of the account can write that file, and an entry can change between two versions,
//! so a saved tick only counts for what it was given to: never on an entry nobody has read, nor on
//! one that was safe then and loses something now. Whatever isn't used stays in the file.

use mcl_settings::Object;

use super::catalog::Row;

/// The words saved: not ticked; or ticked, with what the entry was then.
const OFF: &str = "off";
const SAFE: &str = "safe";
const LOSES: &str = "loses";
const UNREAD: &str = "unread";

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
    pub fn starts(&self, rows: &[Row]) -> Vec<bool> {
        rows.iter().map(|row| self.on(row)).collect()
    }

    fn on(&self, row: &Row) -> bool {
        let Row::Item {
            id, loses, unread, ..
        } = row
        else {
            return false;
        };
        match self.list.get(id).and_then(|word| word.as_str()) {
            Some(OFF) => false,
            Some(LOSES) if !unread => true,
            Some(SAFE | UNREAD) if !unread && loses.is_none() => true,
            _ => by_default(row),
        }
    }

    /// The person ticked or unticked `row`.
    pub fn set(&mut self, row: &Row, on: bool) {
        let Row::Item {
            id, loses, unread, ..
        } = row
        else {
            return;
        };
        let word = match (on, unread) {
            _ if on == by_default(row) => None,
            (false, _) => Some(OFF),
            (true, true) => Some(UNREAD),
            (true, false) if loses.is_some() => Some(LOSES),
            (true, false) => Some(SAFE),
        };
        match word {
            Some(word) => self.list.insert(id.clone(), word.into()),
            None => self.list.remove(id),
        };
        self.changed = true;
    }

    /// The list, when it changed since the last call.
    pub fn unsaved(&mut self) -> Option<Object> {
        std::mem::take(&mut self.changed).then(|| self.list.clone())
    }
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

    /// What an entry is in some version.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Is {
        Safe,
        /// Safe and ticked by default.
        On,
        Loses,
        Unread,
    }
    const ALL: [Is; 4] = [Is::Safe, Is::On, Is::Loses, Is::Unread];

    fn row(id: &str, is: Is) -> Row {
        Row::Item {
            id: id.into(),
            group: "Utilities".into(),
            label: "A label".into(),
            default_on: is == Is::On,
            loses: matches!(is, Is::Loses | Is::Unread).then(|| "It is gone.".into()),
            note: None,
            unread: is == Is::Unread,
            defs: Vec::new(),
            icon: None,
        }
    }

    fn starts(ticks: &Ticks, is: Is) -> bool {
        ticks.starts(&[row("a", is)])[0]
    }

    /// What was ticked or unticked when the entry was `was`, for each thing it may be in the
    /// version that reads it.
    #[test]
    fn a_saved_tick_counts_for_what_it_was_given_to() {
        // Ticked as; then it starts so when it is safe, on by default, a loss, unread.
        for (was, then) in [
            (Is::Safe, [true, true, false, false]),
            (Is::Loses, [true, true, true, false]),
            (Is::Unread, [true, true, false, false]),
            // Nothing saved: the defaults.
            (Is::On, [false, true, false, false]),
        ] {
            let mut ticks = Ticks::default();
            ticks.set(&row("a", was), true);
            let list = ticks.unsaved().expect("changed");
            assert_eq!(list.len(), usize::from(was != Is::On), "{was:?}");
            let next = Ticks::saved(list.clone());
            assert_eq!(ALL.map(|is| starts(&next, is)), then, "ticked as {was:?}");
            // Not used is not lost.
            assert_eq!(next.list, list);
        }
        let mut ticks = Ticks::default();
        ticks.set(&row("a", Is::On), false);
        let next = Ticks::saved(ticks.unsaved().unwrap());
        assert_eq!(ALL.map(|is| starts(&next, is)), [false; 4], "unticked");
    }

    /// Back to how it starts: nothing is saved, so a later default counts again.
    #[test]
    fn only_a_difference_is_saved() {
        for is in ALL {
            let mut ticks = Ticks::default();
            assert_eq!(ticks.unsaved(), None);
            for on in [true, false, true, false, is == Is::On] {
                ticks.set(&row("a", is), on);
                let saved = ticks.unsaved().expect("changed");
                assert_eq!(saved.is_empty(), on == (is == Is::On), "{is:?} {on}");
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
        ticks.set(&heading, true);
        assert_eq!(ticks.unsaved(), None);
    }

    /// Words, types and ids that aren't ours tick nothing, untick nothing, and stay.
    #[test]
    fn what_is_not_known_ticks_nothing_and_stays() {
        let list = serde_json::json!({
            "a": true, "b": 1, "c": ["safe"], "d": { "on": "safe" }, "e": null, "f": "SAFE",
            "g": "safe ", "h": "", "i": "x".repeat(100_000), "of later": "safe",
            "\u{0}\u{1b}[2J\u{202e}": "safe", "": "safe",
        });
        let list = list.as_object().unwrap().clone();
        let mut ticks = Ticks::saved(list.clone());
        for is in ALL {
            let rows: Vec<Row> = "abcdefghi"
                .chars()
                .map(|c| row(&c.to_string(), is))
                .collect();
            assert_eq!(ticks.starts(&rows), [is == Is::On; 9], "{is:?}");
        }
        ticks.set(&row("z", Is::Safe), true);
        let mut wanted = list;
        wanted.insert("z".into(), "safe".into());
        assert_eq!(ticks.unsaved(), Some(wanted));
    }
}
