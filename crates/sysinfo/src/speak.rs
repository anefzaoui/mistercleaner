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
