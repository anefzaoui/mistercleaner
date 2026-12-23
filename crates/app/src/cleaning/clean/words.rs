//! What Custom Clean says about earlier cleans, in words: counts, days and states.

use super::{Day, Deleted, Fate, Kept, Moment, Past, PastState, PutBack};
use crate::pages::custom::{count_text, size_text};

/// "1 file", "2,000 files".
pub fn files(n: u64) -> String {
    let files = if n == 1 { "file" } else { "files" };
    format!("{} {files}", count_text(n))
}

/// "30 December".
pub fn day(d: Day) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = usize::from(d.month).checked_sub(1);
    let month = month.and_then(|m| MONTHS.get(m)).unwrap_or(&"");
    format!("{} {month}", d.day).trim_end().to_string()
}

/// What is said of every deletion for good.
pub const NO_WAY_BACK: &str =
    "Mister Cleaner can't undo this. Recovery programs may still find some of it.";

/// "This frees about 2.1 GB."
pub fn frees(bytes: u64) -> String {
    format!("This frees about {}.", size_text(bytes))
}

/// "Today, 10:42", "20 December, 18:03"; another year's with its year.
pub fn moment(m: Moment) -> String {
    let date = match (m.today, m.this_year) {
        (true, _) => "Today".into(),
        (_, true) => day(m.day),
        _ => format!("{} {}", day(m.day), m.year),
    };
    format!("{date}, {:02}:{:02}", m.hour, m.minute)
}

/// What can still be done with an earlier clean.
pub fn state(s: PastState) -> String {
    match s {
        PastState::Kept(until) => format!("can be undone until {}", day(until)),
        PastState::PartlyUndone { files: 1, .. } => "partly undone: 1 file is still kept".into(),
        PastState::PartlyUndone { files: n, .. } => {
            format!("partly undone: {} are still kept", files(n))
        }
        PastState::Undone => "undone".into(),
        PastState::Over => "7 days are over: ready to be deleted".into(),
        PastState::Deleted => "deleted, can't be undone".into(),
    }
}

/// What an undo did: a line, then one for each reason a file stays kept.
pub fn put_back(b: &PutBack) -> Vec<String> {
    let n: u64 = b.left.iter().map(|(_, n)| n).sum();
    if n == 0 {
        let (are, they) = if b.files == 1 {
            ("is", "it was")
        } else {
            ("are", "they were")
        };
        return vec![format!(
            "Undone: {} {are} back where {they}.",
            files(b.files)
        )];
    }
    let (stay, all) = (if n == 1 { "stays" } else { "stay" }, b.files + n);
    let mut out = vec![format!(
        "{} of {} are back. {} {stay} kept:",
        count_text(b.files),
        files(all),
        count_text(n)
    )];
    out.extend(b.left.iter().map(|(why, n)| {
        let why = match why {
            Kept::Newer => "a newer file is in its place",
            Kept::Later => "a later clean took the same file: undo that one first",
            Kept::Missing => "the kept copy is gone",
            Kept::Denied => "Windows doesn't allow it",
            Kept::Unsafe => "its folder isn't safe any more",
            Kept::OtherAccount => "it belongs to another account",
            Kept::Unknown => "not known until Mister Cleaner is started again",
            Kept::Cut => {
                "being put back when the PC or Mister Cleaner stopped; the kept copy is whole"
            }
        };
        format!("{}: {why}.", files(*n))
    }));
    out
}

/// The question before something is put back over what is in its place: its title and button.
pub fn anyway_question(n: u64) -> (String, String) {
    let all = files(n);
    (format!("Put {all} back anyway?"), format!("Put {all} back"))
}

/// What that question says.
pub const ANYWAY: [&str; 2] = [
    "An earlier undo was cut off in the middle. The kept copy is whole.",
    "What was written there since then is replaced.",
];

/// What a deletion for good did.
pub fn deleted(d: &Deleted) -> String {
    let failed = match d.failed {
        0 => String::new(),
        n => format!(" {} couldn't be deleted.", count_text(n)),
    };
    if d.files == 0 {
        return format!("Nothing was deleted.{failed}");
    }
    format!(
        "Deleted: {}, about {} freed.{failed}",
        files(d.files),
        size_text(d.bytes)
    )
}

/// The question before kept files are deleted for good, and its button.
pub fn delete_question(n: u64) -> (String, String) {
    let kept = if n == 1 { "kept file" } else { "kept files" };
    (
        format!("Delete {} {kept} for good?", count_text(n)),
        format!("Delete {}", files(n)),
    )
}

/// The files still kept of `past`, and their size: what an undo puts back and a deletion frees.
pub fn held(p: &Past) -> (u64, u64) {
    match p.state {
        PastState::PartlyUndone { files, bytes } => (files, bytes),
        s if s.held() => (p.files, p.bytes),
        _ => (0, 0),
    }
}

/// What became of a file.
pub fn fate(f: Fate) -> &'static str {
    match f {
        Fate::Kept => "Kept",
        Fate::Deleted => "Deleted",
        Fate::Back => "Back where it was",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_has_its_month_by_name() {
        assert_eq!(day(Day { month: 12, day: 30 }), "30 December");
        assert_eq!(day(Day { month: 1, day: 1 }), "1 January");
        // Never a panic on a calendar's nonsense.
        assert_eq!(day(Day { month: 0, day: 3 }), "3");
        assert_eq!(day(Day { month: 13, day: 3 }), "3");
    }

    #[test]
    fn an_undo_says_what_stays_kept_and_why() {
        let mut b = PutBack {
            files: 403,
            left: vec![],
            cut: vec![],
        };
        assert_eq!(
            put_back(&b),
            ["Undone: 403 files are back where they were."]
        );
        b = PutBack {
            files: 391,
            left: vec![(Kept::Newer, 11), (Kept::Later, 1)],
            cut: vec![],
        };
        assert_eq!(
            put_back(&b),
            [
                "391 of 403 files are back. 12 stay kept:",
                "11 files: a newer file is in its place.",
                "1 file: a later clean took the same file: undo that one first.",
            ]
        );
    }

    #[test]
    fn every_reason_has_its_own_words() {
        let all = [
            Kept::Newer,
            Kept::Later,
            Kept::Missing,
            Kept::Denied,
            Kept::Unsafe,
            Kept::OtherAccount,
            Kept::Unknown,
            Kept::Cut,
        ];
        let mut said = put_back(&PutBack {
            files: 0,
            left: all.map(|why| (why, 2)).into(),
            cut: vec![],
        });
        assert_eq!(said.len(), all.len() + 1);
        said.sort();
        said.dedup();
        assert_eq!(said.len(), all.len() + 1);
    }

    #[test]
    fn earlier_cleans_have_their_day_and_state() {
        let mut m = Moment {
            year: 2026,
            day: Day { month: 12, day: 3 },
            hour: 9,
            minute: 5,
            today: false,
            this_year: true,
        };
        assert_eq!(moment(m), "3 December, 09:05");
        m.this_year = false;
        assert_eq!(moment(m), "3 December 2026, 09:05");
        m.today = true;
        assert_eq!(moment(m), "Today, 09:05");
        assert_eq!(
            state(PastState::PartlyUndone {
                files: 12,
                bytes: 4096
            }),
            "partly undone: 12 files are still kept"
        );
        assert!(PastState::Over.held() && !PastState::Undone.held());
        assert_eq!(
            delete_question(1),
            (
                "Delete 1 kept file for good?".into(),
                "Delete 1 file".into()
            )
        );
        let d = Deleted {
            files: 401,
            bytes: 2_180 << 20,
            failed: 2,
        };
        assert_eq!(
            deleted(&d),
            "Deleted: 401 files, about 2.1 GB freed. 2 couldn't be deleted."
        );
    }
}
