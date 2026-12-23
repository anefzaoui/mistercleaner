//! What a screen reader is given for a page's facts (#130): each as one sentence, with what the
//! page draws beside its value (a bar, a graph) in words, and the reason where there is no value.
//! The page is the one shown: a value drawn masked is masked here too.

use crate::{Chip, Chips, Row, Table};

/// What a thing on the page is called, and what is said about it after that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spoken {
    pub name: String,
    pub about: Option<String>,
}

/// What is said about a private value while copies leave it out.
const LEFT_OUT: &str = "Copies leave it out while identifying details are hidden in them.";

fn spoken(name: String, about: Vec<String>) -> Spoken {
    Spoken {
        name,
        about: (!about.is_empty()).then(|| about.join(" ")),
    }
}

/// "Label: value"; one alone without the other.
fn pair(label: &str, value: &str) -> String {
    match (label.trim(), value.trim()) {
        (l, "") => l.to_string(),
        ("", v) => v.to_string(),
        (l, v) => format!("{l}: {v}"),
    }
}

fn percent(share: f32) -> i32 {
    (share.clamp(0.0, 1.0) * 100.0).round() as i32
}

/// Whether `value` gives the percentage `pct` itself, rounded its own way ("37.4 %").
fn says_percent(value: &str, pct: i32) -> bool {
    value.match_indices('%').any(|(at, _)| {
        let before = value[..at].trim_end();
        let digits = before
            .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
            .map_or(before, |p| {
                let next = before[p..].chars().next().map_or(1, char::len_utf8);
                &before[p + next..]
            });
        digits
            .parse::<f32>()
            .is_ok_and(|n| (n - pct as f32).abs() <= 1.0)
    })
}

/// A row: its label and its value, and the share its bar shows when the value doesn't give it.
pub fn row(r: &Row, copies_hide: bool) -> Spoken {
    let mut name = pair(&r.label, &r.value);
    if let Some(pct) = r.bar.map(percent)
        && !says_percent(&r.value, pct)
    {
        name += &format!(", {pct} %");
    }
    if let Some(last) = r.trend.last() {
        name += &format!(", now {} % of its highest", percent(*last));
    }
    let mut about: Vec<String> = r.hint.iter().cloned().collect();
    if r.link.is_some() {
        about.push("Enter opens its page.".to_string());
    }
    if r.private && !r.missing && copies_hide {
        about.push(LEFT_OUT.to_string());
    }
    spoken(name, about)
}

/// A chip list: its label, then its chips.
pub fn chips(c: &Chips, copies_hide: bool) -> Spoken {
    let texts: Vec<String> = c.chips.iter().map(Chip::copy_text).collect();
    let private = copies_hide && c.chips.iter().any(|c| c.private);
    let mut about: Vec<String> = c.hint.iter().cloned().collect();
    if private {
        about.push("Copies leave some of it out while identifying details are hidden.".to_string());
    }
    spoken(pair(&c.label, &texts.join(", ")), about)
}

/// One chip.
pub fn chip(c: &Chip, copies_hide: bool) -> Spoken {
    let mut about: Vec<String> = c.hint.iter().cloned().collect();
    if c.private && copies_hide {
        about.push(LEFT_OUT.to_string());
    }
    spoken(c.copy_text(), about)
}

/// A cell in row `r` (of `rows`) and column `c`, after its column's title: its text, or why it
/// has none.
pub fn cell(t: &Table, r: usize, c: usize, copies_hide: bool) -> Spoken {
    let title = t.columns.get(c).map_or("", |c| c.title.as_str());
    let why = t.missing(r, c);
    let text = t.rows.get(r).and_then(|row| row.get(c));
    let text = text.map_or("", String::as_str);
    let mut about = Vec::new();
    if why.is_none() && t.is_private(r, c) && copies_hide {
        about.push(LEFT_OUT.to_string());
    }
    // A reason is a sentence of its own on hover; here it goes on.
    let text = why
        .as_deref()
        .map_or(text, |w| w.strip_suffix('.').unwrap_or(w));
    spoken(pair(title, text), about)
}

/// A table's row `r` (of `rows`): its cells, one after the other.
pub fn table_row(t: &Table, r: usize) -> String {
    let cells: Vec<String> = (0..t.columns.len())
        .map(|c| cell(t, r, c, false).name)
        .collect();
    cells.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bars_share_is_said_once() {
        let say = |value: &str, share| row(&Row::new("Used", value).bar(share), true).name;
        assert_eq!(say("12 GB of 32 GB", 0.375), "Used: 12 GB of 32 GB, 38 %");
        assert_eq!(say("37.4 % (12 GB)", 0.374), "Used: 37.4 % (12 GB)");
        assert_eq!(say("12 GB (37%)", 0.374), "Used: 12 GB (37%)");
        // Another percentage in the value isn't the bar's.
        assert_eq!(say("5 % kept free", 0.6), "Used: 5 % kept free, 60 %");
        assert_eq!(say("é % odd", 0.6), "Used: é % odd, 60 %");
        assert_eq!(say("", 0.0), "Used, 0 %");
    }

    #[test]
    fn a_missing_value_has_nothing_to_leave_out() {
        let r = Row::missing("Serial number", "not reported").private();
        assert_eq!(
            row(&r, true),
            Spoken {
                name: "Serial number: not reported".into(),
                about: None
            }
        );
    }
}
