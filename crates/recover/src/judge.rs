//! How a file is rated. **The best grade needs a proof of the content;** without one the grade is
//! lower and says why. The first line that fits decides, and [`Why`] says which it was:
//!
//! 1. **Still in the Recycle Bin:** excellent, its clusters are its own; poor when Windows had packed
//!    it, which can't be unpacked yet.
//! 2. **Its record says it was empty,** and the record is sound: excellent.
//! 3. **Its place is only a guess** (FAT32 loses half of the number on large drives) and its content
//!    doesn't bear it out: poor. Never lost: nothing is known of the real place.
//! 4. **Lost**, when nothing of it can be there any more:
//!    - no place is recorded, or the place isn't on the drive;
//!    - every one of its clusters is in use again;
//!    - only zeros are left at its place, as an SSD leaves what it erased.
//! 5. **Poor**, when a part is surely gone, or something speaks against it:
//!    - some of its clusters are in use again;
//!    - Windows had compressed or encrypted it;
//!    - its record is damaged or incomplete, or its place can't be read;
//!    - its start doesn't look like the kind of file its name says;
//!    - another deleted file was at the same place, also at exactly the same;
//!    - the order of its clusters is only assumed (FAT32 and exFAT forget it), it has more than one,
//!      and its start and end don't fit together;
//!    - its structure breaks off, or parts of it are zeros.
//! 6. **Excellent**, when its content is proven: it lies inside its own record, which has marks
//!    against half-written ones, or the checksums the file itself carries hold for all of it (PNG).
//! 7. **Fair:** everything else. No other file uses its place now, but one may have in between.
//!
//! "In use" is the file system's own account at the time of the search. A cluster that was used
//! again and then freed again looks free: that is why a free place alone is never excellent.

/// How much of a file is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Excellent,
    Fair,
    Poor,
    Lost,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Excellent => "Excellent",
            State::Fair => "Fair",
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
    /// Its start and its recorded end fit together; what is between them isn't proven.
    Fits,
    /// Its own checksums hold for all of it.
    Proven,
    /// Its structure breaks off before its end.
    Broken,
    /// Its start is right, and further on there are blocks of nothing but zeros.
    PartZeros,
    /// Its start is another kind's, or none.
    Other,
    /// Only zeros.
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
    Guess,
    Broken,
    PartZeros,
    InRecord,
    Proven,
    Unproven,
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
    /// The place itself may be a wrong one.
    pub guess: bool,
    pub content: Content,
}

/// The rule above.
pub fn rate(f: &Facts) -> (State, Why) {
    let fits = matches!(f.content, Content::Fits | Content::Proven);
    if f.in_bin {
        return if f.packed {
            (State::Poor, Why::Packed)
        } else {
            (State::Excellent, Why::InBin)
        };
    }
    if f.size == 0 && !f.damaged {
        return (State::Excellent, Why::Empty);
    }
    if f.guess && !fits {
        return (State::Poor, Why::Guess);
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
    } else if f.in_record {
        return (State::Excellent, Why::InRecord);
    } else if f.content == Content::Unreadable {
        Why::Unreadable
    } else if f.content == Content::Other {
        Why::OtherContent
    } else if f.shared {
        // Also when the content is proven: whose it is, isn't.
        Why::SamePlace
    } else if !f.sure && f.clusters > 1 && !fits {
        Why::Assumed
    } else if f.content == Content::Broken {
        Why::Broken
    } else if f.content == Content::PartZeros {
        Why::PartZeros
    } else if f.content == Content::Proven {
        return (State::Excellent, Why::Proven);
    } else {
        return (State::Fair, Why::Unproven);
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
            Why::OtherContent => "What is at its place doesn't look like this kind of file.".into(),
            Why::Unreadable => "Its place on the drive couldn't be read.".into(),
            Why::SamePlace => {
                "Another deleted file was at the same place. Unless it is the same one under \
                 another name, only one of them can still be there."
                    .into()
            }
            Why::Assumed => {
                "The order of its parts is gone. They are taken to lie one after another.".into()
            }
            Why::InRecord => "It is so small that the drive's file list still holds it.".into(),
            Why::Guess => {
                "The drive forgot a part of where it was: this place is only a guess.".into()
            }
            Why::Broken => "Its content breaks off before its end.".into(),
            Why::PartZeros => {
                "Parts of its place hold only zeros: erased, or never written.".into()
            }
            Why::Proven => "Its content passes its own checksums from start to end.".into(),
            Why::Unproven => {
                "No other file uses its place now. One may have in between: nothing proves that all \
                 of its content is still its own."
                    .into()
            }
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
            Content::Fits => Some("Its start and its end fit together."),
            // The state's reason says it already.
            Content::Proven
            | Content::Broken
            | Content::PartZeros
            | Content::Other
            | Content::Zeros
            | Content::Unreadable => None,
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
        guess: false,
        content: Content::Proven,
    };

    /// The rule, line by line: each case differs from a good file in what its line names.
    #[test]
    fn each_line_of_the_rule() {
        use State::*;
        let g = GOOD;
        for (f, wanted) in [
            (g, (Excellent, Why::Proven)),
            (
                Facts {
                    in_bin: true,
                    used: 3,
                    ..g
                },
                (Excellent, Why::InBin),
            ),
            (
                Facts {
                    in_bin: true,
                    packed: true,
                    ..g
                },
                (Poor, Why::Packed),
            ),
            (
                Facts {
                    size: 0,
                    placed: false,
                    ..g
                },
                (Excellent, Why::Empty),
            ),
            // What a damaged record says of a size is no size.
            (
                Facts {
                    size: 0,
                    placed: false,
                    damaged: true,
                    ..g
                },
                (Lost, Why::NoPlace),
            ),
            (Facts { placed: false, ..g }, (Lost, Why::NoPlace)),
            (Facts { used: 3, ..g }, (Lost, Why::AllUsed)),
            (
                Facts {
                    content: Content::Zeros,
                    ..g
                },
                (Lost, Why::Zeros),
            ),
            (Facts { used: 1, ..g }, (Poor, Why::SomeUsed(1, 3))),
            (Facts { packed: true, ..g }, (Poor, Why::Packed)),
            (Facts { damaged: true, ..g }, (Poor, Why::Damaged)),
            (
                Facts {
                    content: Content::Other,
                    ..g
                },
                (Poor, Why::OtherContent),
            ),
            (
                Facts {
                    content: Content::Unreadable,
                    ..g
                },
                (Poor, Why::Unreadable),
            ),
            (
                Facts {
                    content: Content::Broken,
                    ..g
                },
                (Poor, Why::Broken),
            ),
            (
                Facts {
                    content: Content::PartZeros,
                    ..g
                },
                (Poor, Why::PartZeros),
            ),
            (Facts { shared: true, ..g }, (Poor, Why::SamePlace)),
            // A guessed place is borne out by its content, or says nothing: not even "lost".
            (Facts { guess: true, ..g }, (Excellent, Why::Proven)),
            (
                Facts {
                    guess: true,
                    content: Content::Start,
                    ..g
                },
                (Poor, Why::Guess),
            ),
            (
                Facts {
                    guess: true,
                    used: 3,
                    content: Content::NotCompared,
                    ..g
                },
                (Poor, Why::Guess),
            ),
            (
                Facts {
                    guess: true,
                    content: Content::Zeros,
                    ..g
                },
                (Poor, Why::Guess),
            ),
            (
                Facts {
                    sure: false,
                    content: Content::Start,
                    ..g
                },
                (Poor, Why::Assumed),
            ),
            // One cluster has no order to forget.
            (
                Facts {
                    sure: false,
                    clusters: 1,
                    content: Content::Start,
                    ..g
                },
                (Fair, Why::Unproven),
            ),
            (
                Facts {
                    sure: false,
                    content: Content::Fits,
                    ..g
                },
                (Fair, Why::Unproven),
            ),
            (Facts { sure: false, ..g }, (Excellent, Why::Proven)),
            (
                Facts {
                    in_record: true,
                    clusters: 0,
                    ..g
                },
                (Excellent, Why::InRecord),
            ),
        ] {
            assert_eq!(rate(&f), wanted, "{f:?}");
        }
    }

    /// The best grade needs a proof of the content, whatever else is right.
    #[test]
    fn nothing_unproven_is_excellent() {
        for content in [
            Content::NotCompared,
            Content::NoKnownKind,
            Content::Start,
            Content::Fits,
        ] {
            let f = Facts { content, ..GOOD };
            assert_eq!(rate(&f), (State::Fair, Why::Unproven), "{content:?}");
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
                content: if bit(5) {
                    Content::Other
                } else {
                    Content::Proven
                },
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
                Facts {
                    content: Content::Zeros,
                    ..f
                },
            ] {
                assert!(rate(&worse).0 >= state, "{f:?} -> {worse:?}");
            }
        }
    }

    #[test]
    fn a_share_is_never_none_nor_all() {
        assert!(Why::SomeUsed(1, 100_000).text().starts_with("About 1 %"));
        assert!(
            Why::SomeUsed(99_999, 100_000)
                .text()
                .starts_with("About 99 %")
        );
        assert!(Why::SomeUsed(1, 2).text().starts_with("About 50 %"));
    }
}
