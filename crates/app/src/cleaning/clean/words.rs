//! What Custom Clean says about earlier cleans, in words: counts, days and states.

use super::{CutFile, Day, Deleted, Failed, Fate, Kept, Moment, Past, PastState, PutBack};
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

/// "Deleting the 403 kept files frees about 2.1 GB.", beside buttons of which only one frees anything.
pub fn deleting_frees(files: u64, bytes: u64) -> String {
    let kept = match files {
        1 => "the kept file".into(),
        n => format!("the {} kept files", count_text(n)),
    };
    format!("Deleting {kept} frees about {}.", size_text(bytes))
}

/// "This frees about 2.1 GB."
pub fn frees(bytes: u64) -> String {
    format!("This frees about {}.", size_text(bytes))
}

/// An order that wasn't started: only here nothing was changed.
pub fn failed(f: &Failed) -> String {
    format!("Nothing was changed. {}", why(f))
}

/// An order that ended early, or nobody knows how far it came.
pub fn unfinished(f: &Failed) -> Vec<String> {
    vec!["This couldn't be finished.".into(), why(f)]
}

/// The list of the earlier cleans, when it couldn't be read.
pub fn list_unread(f: &Failed) -> String {
    let why = why(f);
    format!("The list of cleans couldn't be read. {why} Press Past cleans to try again.")
}

/// The files of a clean, when they couldn't be read.
pub fn files_unread(f: &Failed) -> Vec<String> {
    vec!["The files of this clean couldn't be read.".into(), why(f)]
}

fn why(f: &Failed) -> String {
    match f {
        Failed::NoRoom(drive) => {
            format!("There isn't enough free space on {drive} to note what is moved.")
        }
        Failed::Insecure(folder) => format!(
            "Other accounts can write to the folder where Mister Cleaner keeps files: {folder}."
        ),
        Failed::InUse => "Another program is looking into Mister Cleaner's folder just now, \
                          often a virus scanner."
            .into(),
        Failed::Busy => "Another Mister Cleaner is at work.".into(),
        Failed::OtherPage => "Another page of Mister Cleaner is at work.".into(),
        Failed::Raised => "Started as administrator, Mister Cleaner doesn't touch your own files. \
                           Start it normally to do that."
            .into(),
        Failed::Folder(name) => format!(
            "Windows didn't say where your {name} folder is, so Mister Cleaner can't make sure to \
             leave it alone."
        ),
        Failed::Inside => {
            "Something went wrong inside Mister Cleaner; the log has the details.".into()
        }
    }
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
        PastState::Kept => "can be undone".into(),
        PastState::PartlyUndone { files: 1, .. } => "partly undone: 1 file is still kept".into(),
        PastState::PartlyUndone { files: n, .. } => {
            format!("partly undone: {} are still kept", files(n))
        }
        PastState::Undone => "undone".into(),
        PastState::Deleted => "deleted, can't be undone".into(),
    }
}

/// What an undo did: a line, then one for each reason a file stays kept, and one for those whose
/// kept copy is gone, as they don't stay.
pub fn put_back(b: &PutBack) -> Vec<String> {
    let count = |gone: bool| -> u64 {
        let of = |(why, n): &(Kept, u64)| (gone == (*why == Kept::Missing)).then_some(*n);
        b.left.iter().filter_map(of).sum()
    };
    let (stay, gone) = (count(false), count(true));
    let all = b.files + stay + gone;
    let mut out = vec![if b.files == all {
        let (are, they) = if all == 1 {
            ("is", "it was")
        } else {
            ("are", "they were")
        };
        format!("Undone: {} {are} back where {they}.", files(all))
    } else {
        let kept = match stay {
            0 => String::new(),
            1 => " 1 stays kept:".into(),
            n => format!(" {} stay kept:", count_text(n)),
        };
        format!("{} of {} are back.{kept}", count_text(b.files), files(all))
    }];
    // Those that are gone come last.
    let mut left: Vec<(Kept, u64)> = b.left.iter().copied().filter(|(_, n)| *n > 0).collect();
    left.sort_by_key(|(why, _)| *why == Kept::Missing);
    out.extend(left.iter().map(|(why, n)| {
        let why = match why {
            Kept::Newer => "a newer file is in its place",
            Kept::Later => "a later clean took the same file: undo that one first",
            Kept::Missing => {
                return format!("{} can't come back: the kept copy is gone.", files(*n));
            }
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

/// What that question says, before it names the files.
pub fn anyway(all: &[CutFile]) -> Vec<String> {
    if all.len() == 1 {
        vec![
            "An earlier undo was cut off in the middle. The kept copy is whole.".into(),
            "This file is replaced by it, with all that was written there since then:".into(),
        ]
    } else {
        vec![
            "An earlier undo was cut off in the middle. The kept copies are whole.".into(),
            "These files are replaced by them, with all that was written there since then:".into(),
        ]
    }
}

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

/// The question before the kept files of so many cleans are deleted for good, and its button.
pub fn delete_question(n: u64, cleans: usize) -> (String, String) {
    let kept = if n == 1 { "kept file" } else { "kept files" };
    let of = match cleans {
        0 | 1 => String::new(),
        c => format!(" of {} cleans", count_text(c as u64)),
    };
    (
        format!("Delete {} {kept}{of} for good?", count_text(n)),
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

    /// A file whose kept copy is gone doesn't stay kept, and isn't counted as such.
    #[test]
    fn a_lost_copy_does_not_stay_kept() {
        let mut b = PutBack {
            files: 400,
            left: vec![(Kept::Missing, 1), (Kept::Newer, 2)],
            cut: vec![],
        };
        assert_eq!(
            put_back(&b),
            [
                "400 of 403 files are back. 2 stay kept:",
                "2 files: a newer file is in its place.",
                "1 file can't come back: the kept copy is gone.",
            ]
        );
        b.left.pop();
        assert_eq!(put_back(&b)[0], "400 of 401 files are back.");
    }

    #[test]
    fn what_is_deleted_or_replaced_is_counted() {
        assert_eq!(
            delete_question(300, 2).0,
            "Delete 300 kept files of 2 cleans for good?"
        );
        assert_eq!(
            deleting_frees(1, 4096),
            "Deleting the kept file frees about 4.0 KB."
        );
    }

    /// Whatever stops an order before it starts says that nothing was changed; after that, and of a
    /// list, nothing does.
    #[test]
    fn only_an_order_that_never_started_changed_nothing() {
        for f in [
            Failed::NoRoom("C:".into()),
            Failed::Insecure("X".into()),
            Failed::InUse,
            Failed::Busy,
            Failed::OtherPage,
            Failed::Raised,
            Failed::Folder("Documents".into()),
            Failed::Inside,
        ] {
            assert!(failed(&f).contains("Nothing was changed"), "{f:?}");
            let others = [unfinished(&f), files_unread(&f), vec![list_unread(&f)]];
            assert!(!others.concat().concat().contains("changed"), "{f:?}");
        }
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
        assert!(PastState::Kept.held() && !PastState::Undone.held());
        assert_eq!(state(PastState::Kept), "can be undone");
        assert_eq!(
            delete_question(1, 1),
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
