//! How a file is rated. The first line that fits decides, and [`Why`] says which it was:
//!
//! 1. **Still in the Recycle Bin:** excellent. Its clusters are its own.
//! 2. **Lost**, when nothing of it can be there any more:
//!    - no place is recorded, or the place isn't on the drive;
//!    - every one of its clusters is in use again;
//!    - only zeros are left at its start, as an SSD leaves what it erased.
//! 3. **Poor**, when a part is surely gone or nobody can tell:
//!    - some of its clusters are in use again;
//!    - Windows had compressed or encrypted it, which can't be unpacked yet;
//!    - its record is damaged or incomplete;
//!    - its start doesn't look like the kind of file its name says;
//!    - another deleted file was at the same place, and only one of them can still be there;
//!    - its place is only assumed (FAT32 and exFAT forget the order of a file's clusters), it is
//!      longer than one cluster, and its structure doesn't lead to its recorded end.
//! 4. **Excellent:** everything else. [`Content`] says whether the content was compared: for a kind of
//!    file without a known start, "free" is all that is known.
//!
//! "In use" is the file system's own account at the time of the search. A cluster that was used
//! again and then freed again looks free: that is what comparing the content is for, and why it
//! can't be left out of what the page says.

/// How much of a file is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Excellent,
    Poor,
    Lost,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Excellent => "Excellent",
            State::Poor => "Poor",
            State::Lost => "Lost",
        }
    }
}

/// What comparing a file's content with its kind gave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Content {
    /// It wasn't looked at: there was no reason to, or the search was stopped before.
    #[default]
    NotCompared,
    /// The name says no kind whose start is known.
    NoKnownKind,
    /// Its start is that kind's.
    Start,
    /// Its structure leads from its start to its recorded end.
    Whole,
    /// Its start is another kind's, or none.
    Other,
    /// Only zeros at its start.
    Zeros,
    Unreadable,
}

/// What decided a file's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    InBin,
    Empty,
    NoPlace,
    AllUsed,
    Zeros,
    /// Clusters used again, of all.
    SomeUsed(u64, u64),
    Packed,
    Damaged,
    OtherContent,
    Unreadable,
    SamePlace,
    Assumed,
    InRecord,
    Free,
}

/// What is known of a file when it is rated.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    pub in_bin: bool,
    pub size: u64,
    /// Its place is known, and all of it is on the drive.
    pub placed: bool,
    pub in_record: bool,
    /// How many clusters it has on the drive, and how many of them are in use.
    pub clusters: u64,
    pub used: u64,
    pub packed: bool,
    pub damaged: bool,
    /// Another deleted file was at the same place.
    pub shared: bool,
    /// The order of its clusters was recorded.
    pub sure: bool,
    pub content: Content,
}

/// The rule above.
pub fn rate(f: &Facts) -> (State, Why) {
    if f.in_bin {
        return (State::Excellent, Why::InBin);
    }
    if f.size == 0 && !f.damaged {
        return (State::Excellent, Why::Empty);
    }
    if !f.placed {
        return (State::Lost, Why::NoPlace);
    }
    if !f.in_record && f.clusters > 0 && f.used >= f.clusters {
        return (State::Lost, Why::AllUsed);
    }
    if f.content == Content::Zeros {
        return (State::Lost, Why::Zeros);
    }
    let poor = if f.used > 0 {
        Why::SomeUsed(f.used, f.clusters)
    } else if f.packed {
        Why::Packed
    } else if f.damaged {
        Why::Damaged
    } else if f.content == Content::Unreadable {
        Why::Unreadable
    } else if f.content == Content::Other {
        Why::OtherContent
    } else if f.shared {
        Why::SamePlace
    } else if !f.sure && f.clusters > 1 && f.content != Content::Whole {
        Why::Assumed
    } else if f.in_record {
        return (State::Excellent, Why::InRecord);
    } else {
        return (State::Excellent, Why::Free);
    };
    (State::Poor, poor)
}

impl Why {
    /// A sentence for people.
    pub fn text(self) -> String {
        match self {
            Why::InBin => "It is still in the Recycle Bin.".into(),
            Why::Empty => "The file was empty.".into(),
            Why::NoPlace => "Nothing says any more where on the drive it was.".into(),
            Why::AllUsed => "Its whole place on the drive is used by other files now.".into(),
            Why::Zeros => {
                "Only zeros are left at its place. SSDs erase deleted files by themselves.".into()
            }
            Why::SomeUsed(used, all) => {
                // Never "0 %" for a part that is gone, nor "100 %" while some is left.
                let share = (used as f64 * 100.0 / all.max(1) as f64).round();
                let share = share.clamp(1.0, 99.0);
                format!("About {share} % of its place is used by other files now.")
            }
            Why::Packed => {
                "Windows had packed it, and Mister Cleaner can't unpack that yet.".into()
            }
            Why::Damaged => "What the drive still says about it is damaged.".into(),
            Why::OtherContent => {
                "What is at its place doesn't look like this kind of file.".into()
            }
            Why::Unreadable => "Its place on the drive couldn't be read.".into(),
            Why::SamePlace => {
                "Another deleted file was at the same place. Only one of them can still be there."
                    .into()
            }
            Why::Assumed => {
                "The order of its parts is gone. They are taken to lie one after another.".into()
            }
            Why::InRecord => "It is so small that the drive's file list still holds it.".into(),
            Why::Free => "No other file has used its place since.".into(),
        }
    }
}

impl Content {
    /// What there is to say of the comparison beside the state's reason.
    pub fn text(self) -> Option<&'static str> {
        match self {
            Content::NoKnownKind => {
                Some("Its content can't be checked: this kind of file has no known start.")
            }
            Content::NotCompared => Some("Its content wasn't checked."),
            Content::Start => Some("It starts as this kind of file does."),
            Content::Whole => Some("Its content is complete from start to end."),
            Content::Other | Content::Zeros | Content::Unreadable => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Facts = Facts {
        in_bin: false,
        size: 10_000,
        placed: true,
        in_record: false,
        clusters: 3,
        used: 0,
        packed: false,
        damaged: false,
        shared: false,
        sure: true,
        content: Content::Start,
    };

    /// The rule, line by line: each case differs from a good file in what its line names.
    #[test]
    fn each_line_of_the_rule() {
        use State::*;
        let g = GOOD;
        for (f, wanted) in [
            (g, (Excellent, Why::Free)),
            (Facts { in_bin: true, used: 3, ..g }, (Excellent, Why::InBin)),
            (Facts { size: 0, placed: false, ..g }, (Excellent, Why::Empty)),
            (Facts { placed: false, ..g }, (Lost, Why::NoPlace)),
            (Facts { used: 3, ..g }, (Lost, Why::AllUsed)),
            (Facts { content: Content::Zeros, ..g }, (Lost, Why::Zeros)),
            (Facts { used: 1, ..g }, (Poor, Why::SomeUsed(1, 3))),
            (Facts { packed: true, ..g }, (Poor, Why::Packed)),
            (Facts { damaged: true, ..g }, (Poor, Why::Damaged)),
            (Facts { content: Content::Other, ..g }, (Poor, Why::OtherContent)),
            (Facts { content: Content::Unreadable, ..g }, (Poor, Why::Unreadable)),
            (Facts { shared: true, ..g }, (Poor, Why::SamePlace)),
            (Facts { sure: false, ..g }, (Poor, Why::Assumed)),
            // One cluster has no order to forget; a file that is whole proves its place.
            (Facts { sure: false, clusters: 1, ..g }, (Excellent, Why::Free)),
            (Facts { sure: false, content: Content::Whole, ..g }, (Excellent, Why::Free)),
            (Facts { in_record: true, clusters: 0, ..g }, (Excellent, Why::InRecord)),
            (Facts { content: Content::NoKnownKind, ..g }, (Excellent, Why::Free)),
            (Facts { content: Content::NotCompared, ..g }, (Excellent, Why::Free)),
        ] {
            assert_eq!(rate(&f), wanted, "{f:?}");
        }
    }

    /// A worse fact never gives a better state.
    #[test]
    fn a_worse_fact_never_rates_better() {
        for bits in 0..64u32 {
            let bit = |n: u32| bits >> n & 1 == 1;
            let f = Facts {
                packed: bit(0),
                damaged: bit(1),
                shared: bit(2),
                sure: !bit(3),
                used: u64::from(bit(4)),
                content: if bit(5) { Content::Other } else { Content::Start },
                ..GOOD
            };
            let state = rate(&f).0;
            for worse in [
                Facts { packed: true, ..f },
                Facts { damaged: true, ..f },
                Facts { shared: true, ..f },
                Facts { sure: false, ..f },
                Facts { used: 3, ..f },
                Facts { placed: false, ..f },
                Facts { content: Content::Zeros, ..f },
            ] {
                assert!(rate(&worse).0 >= state, "{f:?} -> {worse:?}");
            }
        }
    }

    #[test]
    fn a_share_is_never_none_nor_all() {
        assert!(Why::SomeUsed(1, 100_000).text().starts_with("About 1 %"));
        assert!(Why::SomeUsed(99_999, 100_000).text().starts_with("About 99 %"));
        assert!(Why::SomeUsed(1, 2).text().starts_with("About 50 %"));
    }
}
