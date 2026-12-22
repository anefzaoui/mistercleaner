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
