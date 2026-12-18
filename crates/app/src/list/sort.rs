//! A list's sort (#111), adapted from Mister Download Manager's (`view_items` and `sort_key`):
//! a click on a column's header sorts by it, ascending, then descending, then not at all (the
//! list's own order). Each row's key is worked out once per sort, not at every comparison: a
//! number where the column shows one (sizes in bytes, counts, dates), else the text's sort key
//! as the user's language sorts text: without regard to case, accented letters with their own,
//! and numbers inside a name by value, as Explorer sorts names. Rows without a value ("needs its
//! own code, not yet", "not reported") come last in both directions, and rows with equal keys
//! keep their own order (a stable sort).

use std::cmp::Ordering;

/// A row's value in the sorted column.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    /// A number: sizes in bytes, counts, times.
    Num(f64),
    /// Text, sorted by its sort key ([`text_keys_by`]).
    Text(String),
    /// No value: after every row that has one, in both directions.
    Missing,
}

impl Key {
    /// Text, its sort key worked out with the other rows' ([`text_keys_by`]).
    pub fn text(s: &str) -> Key {
        Key::Text(s.to_owned())
    }
}

/// A row's value as compared: text by its sort key's bytes.
enum Sorted {
    Num(f64),
    Text(Vec<u8>),
    Missing,
}

impl Sorted {
    /// Two keys of rows that both have a value: numbers by value, text by its key; a number
    /// before text, should a column hold both.
    fn cmp_present(&self, other: &Sorted) -> Ordering {
        match (self, other) {
            (Sorted::Num(a), Sorted::Num(b)) => a.total_cmp(b),
            (Sorted::Text(a), Sorted::Text(b)) => a.cmp(b),
            (Sorted::Num(_), Sorted::Text(_)) => Ordering::Less,
            (Sorted::Text(_), Sorted::Num(_)) => Ordering::Greater,
            _ => Ordering::Equal,
        }
    }
}

/// Windows' sort key for the user's language, where there is one.
fn user_key(s: &str) -> Option<Vec<u8>> {
    #[cfg(windows)]
    return crate::win32::sort_key(s, crate::win32::Collation::User);
    #[cfg(not(windows))]
    {
        let _ = s;
        None
    }
}

/// The sort keys of `texts` as a sort makes them ([`text_keys_by`] with Windows' key for the
/// user's language), for tests that check an order.
#[cfg(test)]
pub fn text_keys(texts: &[&str]) -> Vec<Vec<u8>> {
    text_keys_by(texts, user_key)
}

/// The sort keys of `texts`, all made one way: `os`'s (Windows' key) when it makes every one,
/// else ours ([`plain_key`]) for all, so a sort never compares a key of one kind with one of the
/// other.
fn text_keys_by(texts: &[&str], os: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<Vec<u8>> {
    texts
        .iter()
        .map(|s| os(s))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_else(|| texts.iter().map(|s| plain_key(s)).collect())
}

/// A sort key for `s` where Windows can't make one (another system, or Windows refusing): its
/// letters in lower case (Unicode's, a character at a time) and each run of digits by value
/// (its length, then its digits, leading zeros left out), digits before letters. Accented
/// letters sort after the plain ones here.
pub fn plain_key(s: &str) -> Vec<u8> {
    let mut key = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut digits = String::from(c);
            while let Some(d) = chars.next_if(|d| d.is_ascii_digit()) {
                digits.push(d);
            }
            let digits = digits.trim_start_matches('0');
            // 1: before every letter's byte; the length first, so 10 comes after 9.
            key.push(1);
            key.push(u8::try_from(digits.len()).unwrap_or(u8::MAX));
            key.extend_from_slice(digits.as_bytes());
        } else {
            for l in c.to_lowercase() {
                let mut buf = [0u8; 4];
                key.extend_from_slice(l.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    key
}

/// The sort after a click on column `col`'s header: ascending, then descending, then none.
pub fn cycle(sort: Option<(usize, bool)>, col: usize) -> Option<(usize, bool)> {
    match sort {
        Some((c, true)) if c == col => Some((c, false)),
        Some((c, false)) if c == col => None,
        _ => Some((col, true)),
    }
}

/// `ids` in the order of `sort` (column, ascending), `key(id, column)` asked once per row; with
/// no sort, as given.
pub fn order(
    ids: &[usize],
    sort: Option<(usize, bool)>,
    key: impl Fn(usize, usize) -> Key,
) -> Vec<usize> {
    order_by(ids, sort, key, user_key)
}

/// [`order`] with `os` for Windows' text key.
fn order_by(
    ids: &[usize],
    sort: Option<(usize, bool)>,
    key: impl Fn(usize, usize) -> Key,
    os: impl Fn(&str) -> Option<Vec<u8>>,
) -> Vec<usize> {
    let Some((col, asc)) = sort else {
        return ids.to_vec();
    };
    let keys: Vec<Key> = ids.iter().map(|&id| key(id, col)).collect();
    let texts: Vec<&str> = keys
        .iter()
        .filter_map(|k| match k {
            Key::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    let mut text_keys = text_keys_by(&texts, os).into_iter();
    let mut keyed: Vec<(Sorted, usize)> = keys
        .iter()
        .zip(ids)
        .map(|(k, &id)| {
            let sorted = match k {
                Key::Num(v) => Sorted::Num(*v),
                Key::Text(_) => Sorted::Text(text_keys.next().unwrap_or_default()),
                Key::Missing => Sorted::Missing,
            };
            (sorted, id)
        })
        .collect();
    // `sort_by` is stable: equal keys keep the list's own order.
    keyed.sort_by(|(a, _), (b, _)| match (a, b) {
        (Sorted::Missing, Sorted::Missing) => Ordering::Equal,
        (Sorted::Missing, _) => Ordering::Greater,
        (_, Sorted::Missing) => Ordering::Less,
        _ => {
            let ord = a.cmp_present(b);
            if asc { ord } else { ord.reverse() }
        }
    });
    keyed.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_click_cycles_ascending_descending_unsorted() {
        let s = cycle(None, 2);
        assert_eq!(s, Some((2, true)));
        let s = cycle(s, 2);
        assert_eq!(s, Some((2, false)));
        assert_eq!(cycle(s, 2), None);
        // Another column starts again at ascending.
        assert_eq!(cycle(Some((2, false)), 1), Some((1, true)));
    }

    #[test]
    fn numbers_sort_by_value_not_by_their_text() {
        // As shown: "9 KB", "10 bytes", "1.5 MB", "100 KB"; by bytes.
        let bytes = [9 * 1024, 10, 1_572_864, 100 * 1024];
        let key = |id: usize, _| Key::Num(bytes[id] as f64);
        assert_eq!(order(&[0, 1, 2, 3], Some((0, true)), key), [1, 0, 3, 2]);
        assert_eq!(order(&[0, 1, 2, 3], Some((0, false)), key), [2, 3, 0, 1]);
    }

    /// `names` sorted ascending with `os` for Windows' text key.
    fn sorted<'a>(names: &[&'a str], os: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<&'a str> {
        let ids: Vec<usize> = (0..names.len()).collect();
        order_by(&ids, Some((0, true)), |id, _| Key::text(names[id]), os)
            .into_iter()
            .map(|i| names[i])
            .collect()
    }

    /// A text's key from Windows, or none.
    type OsKey = fn(&str) -> Option<Vec<u8>>;

    /// Ours, and Windows' with the rules that are the same on every PC (not the user's
    /// language, which a test can't count on).
    fn both_keys() -> Vec<OsKey> {
        let ours: OsKey = |_| None;
        #[cfg(windows)]
        return vec![ours, invariant];
        #[cfg(not(windows))]
        vec![ours]
    }

    #[cfg(windows)]
    fn invariant(s: &str) -> Option<Vec<u8>> {
        crate::win32::sort_key(s, crate::win32::Collation::Invariant)
    }

    #[test]
    fn text_sorts_without_regard_to_case() {
        // A case-sensitive sort puts the capitals first: Apple, Cherry, apricot, banana.
        for os in both_keys() {
            assert_eq!(
                sorted(&["banana", "Apple", "Cherry", "apricot"], os),
                ["Apple", "apricot", "banana", "Cherry"]
            );
        }
    }

    #[test]
    fn numbers_inside_names_sort_by_value() {
        // By characters: Item 1, Item 10, Item 2, Item 9.
        for os in both_keys() {
            assert_eq!(
                sorted(&["Item 10", "Item 2", "Item 9", "Item 1", "Item 100"], os),
                ["Item 1", "Item 2", "Item 9", "Item 10", "Item 100"]
            );
        }
    }

    /// Windows' key: an accented letter sorts with its plain one, not after z (as its bytes
    /// would). With the invariant rules, so the test reads the same in every language.
    #[cfg(windows)]
    #[test]
    fn accented_letters_sort_with_their_plain_ones() {
        assert_eq!(
            sorted(&["zebra", "Éclair", "echo", "apple", "Ecrire"], invariant),
            ["apple", "echo", "Éclair", "Ecrire", "zebra"]
        );
    }

    /// Windows failing on one text: every row of that sort takes our key, not a mix of the two
    /// kinds (which don't compare).
    #[test]
    fn one_text_windows_cant_key_puts_the_whole_sort_on_ours() {
        // A stand-in for Windows whose keys run backwards, and fail on "cherry".
        let os = |s: &str| (s != "cherry").then(|| s.bytes().map(|b| 255 - b).collect());
        let names = ["banana", "cherry", "apple", "date"];
        assert_eq!(sorted(&names, os), ["apple", "banana", "cherry", "date"]);
        // Without the failure, its keys are used: backwards.
        let os = |s: &str| Some(s.bytes().map(|b| 255 - b).collect());
        assert_eq!(sorted(&names, os), ["date", "cherry", "banana", "apple"]);
        assert_eq!(
            text_keys_by(&names, |s| (s != "cherry").then(Vec::new)),
            names.map(plain_key)
        );
    }

    #[test]
    fn missing_values_come_last_in_both_directions() {
        let v = [Some(5.0), None, Some(1.0), None, Some(3.0)];
        let key = |id: usize, _| v[id].map_or(Key::Missing, Key::Num);
        assert_eq!(
            order(&[0, 1, 2, 3, 4], Some((0, true)), key),
            [2, 4, 0, 1, 3]
        );
        assert_eq!(
            order(&[0, 1, 2, 3, 4], Some((0, false)), key),
            [0, 4, 2, 1, 3]
        );
    }

    #[test]
    fn equal_keys_keep_the_lists_own_order_in_both_directions() {
        let v = [2.0, 1.0, 2.0, 1.0, 2.0];
        let key = |id: usize, _| Key::Num(v[id]);
        assert_eq!(
            order(&[0, 1, 2, 3, 4], Some((0, true)), key),
            [1, 3, 0, 2, 4]
        );
        assert_eq!(
            order(&[0, 1, 2, 3, 4], Some((0, false)), key),
            [0, 2, 4, 1, 3]
        );
    }

    #[test]
    fn unsorted_is_the_lists_own_order_and_each_key_is_asked_once() {
        let calls = std::cell::Cell::new(0);
        let key = |id: usize, _| {
            calls.set(calls.get() + 1);
            Key::Num(-(id as f64))
        };
        assert_eq!(order(&[3, 1, 2], None, key), [3, 1, 2]);
        assert_eq!(calls.get(), 0);
        assert_eq!(order(&[3, 1, 2, 0], Some((0, true)), key), [3, 2, 1, 0]);
        assert_eq!(calls.get(), 4);
    }
}
