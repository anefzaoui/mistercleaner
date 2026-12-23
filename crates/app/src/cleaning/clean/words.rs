//! What Custom Clean says about a clean, in words: counts, reasons and days.

use super::{
    Cleaned, Counts, CutFile, Cutoff, Day, Deleted, End, Failed, Fate, Found, How, ItemCleaned,
    Kept, Moment, OpenProgram, Past, PastState, PutBack, Why,
};
use crate::pages::custom::{count_text, size_text};

/// The most reasons the question gives a line each.
const REASONS: usize = 4;

/// "1 file", "2,000 files".
pub fn files(n: u64) -> String {
    counted(n, "file", "files")
}

fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count_text(n), if n == 1 { one } else { many })
}

/// "18 registry entries".
pub fn entries(n: u64) -> String {
    counted(n, "registry entry", "registry entries")
}

/// The question: "Clean 412 files, about 2.1 GB?".
pub fn question(c: &Counts) -> String {
    if c.files == 0 {
        return format!("Clean {}?", entries(c.registry));
    }
    format!("Clean {}, about {}?", files(c.files), size_text(c.bytes))
}

/// The button that starts it: "Clean 412 files".
pub fn clean_button(c: &Counts) -> String {
    if c.files == 0 {
        return format!("Clean {}", counted(c.registry, "entry", "entries"));
    }
    format!("Clean {}", files(c.files))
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

/// A reason after a count: "6 in use".
pub fn why(w: Why) -> &'static str {
    match w {
        Why::InUse => "in use",
        Why::Changed => "changed since",
        Why::Gone => "already gone",
        Why::Denied => "not allowed",
        Why::ReadOnly => "read-only",
        Why::Cloud => "in the cloud",
        Why::OtherDrive => "on another drive",
        Why::Excluded => "excluded",
        Why::NotEmpty => "folder not empty",
        Why::Refused => "not a safe place",
        Why::Recent => "too recent",
        Why::Rights => "needs administrator rights",
        Why::Unread => "not checked yet",
    }
}

/// What stays, the most first, without what went by itself; the first in the page's own order
/// where the counts are the same.
fn stayed(left: &[(Why, u64)]) -> Vec<(Why, u64)> {
    let mut out: Vec<(Why, u64)> = left
        .iter()
        .copied()
        .filter(|(w, n)| *w != Why::Gone && *n > 0)
        .collect();
    out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    out
}

/// Nothing would be cleaned, and why: "Nothing to clean. 9 files stay: 6 too recent, 3
/// read-only."
pub fn nothing(c: &Counts) -> String {
    let left = stayed(&c.left);
    let n: u64 = left.iter().map(|(_, n)| n).sum();
    if n == 0 {
        return "Nothing to clean.".into();
    }
    let stay = if n == 1 { "stays" } else { "stay" };
    let reasons: Vec<String> = left
        .iter()
        .map(|(w, n)| format!("{} {}", count_text(*n), why(*w)))
        .collect();
    format!(
        "Nothing to clean. {} {stay}: {}.",
        files(n),
        reasons.join(", ")
    )
}

/// The question's lines about what stays, one for each reason, and how many reasons have no
/// line (none, with `all`).
pub fn stays(left: &[(Why, u64)], all: bool) -> (Vec<String>, usize) {
    let left = stayed(left);
    let most = if all { left.len() } else { REASONS };
    let lines = left.iter().take(most).map(|(w, n)| line(*w, *n));
    (lines.collect(), left.len().saturating_sub(most))
}

/// One reason's line in the question.
fn line(w: Why, n: u64) -> String {
    let one = n == 1;
    let (is, was, needs) = if one {
        ("is", "was", "needs")
    } else {
        ("are", "were", "need")
    };
    let rest = match w {
        Why::InUse => format!("{is} open in a program."),
        Why::Changed => format!("{was} changed just now."),
        Why::Gone => format!("{is} already gone."),
        Why::Denied => "can't be taken: Windows doesn't allow it.".into(),
        Why::ReadOnly => format!("{is} marked read-only."),
        Why::Cloud => format!("{is} kept in the cloud (OneDrive and others)."),
        Why::OtherDrive => format!("{is} on another drive and can't be kept."),
        Why::Excluded => format!("{is} on your list of exclusions."),
        Why::NotEmpty => format!("{is} in a folder that isn't empty."),
        Why::Refused => format!("{is} in places Mister Cleaner doesn't clean."),
        Why::Recent => format!("{was} made or changed in the last 24 hours."),
        Why::Rights => format!("{needs} administrator rights. That isn't possible yet."),
        Why::Unread => format!("{is} from entries nobody has checked yet."),
    };
    format!("{} {rest}", files(n))
}

/// More files than fit: "50,000 of 63,120 files now, the rest in the next clean."
pub fn rest(now: u64, rest: u64) -> String {
    format!(
        "{} of {} now, the rest in the next clean.",
        count_text(now),
        files(now + rest)
    )
}

/// Not one more file fits, in two sentences.
pub fn full(held: u64) -> String {
    let (are, them) = if held == 1 {
        ("is", "it")
    } else {
        ("are", "them")
    };
    format!(
        "Nothing was cleaned: {} from earlier cleans {are} still kept, and no more fit. Put {them} \
         back or delete {them} for good first.",
        files(held)
    )
}

/// A running program's line in the question. Only one with a window can be closed by the person.
pub fn open(p: &OpenProgram) -> String {
    let (how, close) = if p.background {
        ("still running in the background", "")
    } else {
        ("open", " Close it to clean them too.")
    };
    format!(
        "{} is {how}: its files will be left{}.{close}",
        p.name,
        size_of(p)
    )
}

/// Next to a program's line when nothing goes: the other ticked items weren't left because of it.
pub fn others_empty(n: usize) -> String {
    match n {
        1 => "The other ticked item has nothing to clean.".into(),
        n => format!(
            "The {} other ticked items have nothing to clean.",
            count_text(n as u64)
        ),
    }
}

/// The same after the clean.
pub fn was_open(p: &OpenProgram) -> String {
    let how = if p.background {
        "was still running in the background"
    } else {
        "was open"
    };
    format!("{} {how}: its files were left{}.", p.name, size_of(p))
}

/// " (812 files, 340 MB)": what stays because of a program that runs.
fn size_of(p: &OpenProgram) -> String {
    match p.files {
        0 => String::new(),
        n => format!(" ({}, {})", files(n), size_text(p.bytes)),
    }
}

/// What the person loses: the first two by name, and how many more there are.
pub fn loses(names: &[String]) -> (String, usize) {
    match names {
        [a, b] => (format!("{a} and {b}"), 0),
        [a, b, rest @ ..] => (format!("{a}, {b}"), rest.len()),
        _ => (names.concat(), 0),
    }
}

/// The most reasons behind an item's name.
const ROW_REASONS: usize = 3;

/// "403 files", "18 registry entries", or both.
fn went(c: &Counts) -> String {
    match (c.files, c.registry) {
        (n, 0) => files(n),
        (0, r) => entries(r),
        (n, r) => format!("{} and {}", files(n), entries(r)),
    }
}

fn stayed_count(c: &Counts) -> u64 {
    stayed(&c.left).iter().map(|(_, n)| n).sum()
}

/// The result's first line.
pub fn cleaned(c: &Cleaned) -> String {
    let done = if c.how == How::Keep {
        "Cleaned"
    } else {
        "Deleted"
    };
    let running: u64 = c
        .items
        .iter()
        .filter_map(|i| i.open.as_ref())
        .map(|p| p.files)
        .sum();
    let stay = match stayed_count(&c.all) + running {
        0 => String::new(),
        n => format!(" {} stayed.", count_text(n)),
    };
    let none = c.all.files + c.all.registry == 0;
    let verb = if c.all.files + c.all.registry == 1 {
        "was"
    } else {
        "were"
    };
    let done_so_far = if none {
        "Nothing was cleaned".to_string()
    } else {
        format!("{} {verb} {}", went(&c.all), done.to_lowercase())
    };
    match &c.end {
        End::Whole if none => format!("Nothing was cleaned.{stay}"),
        End::Whole => {
            let size = if c.all.files > 0 {
                format!(", {}", size_text(c.all.bytes))
            } else {
                String::new()
            };
            format!(
                "{done}: {}{size}, in {:.1} s.{stay}",
                went(&c.all),
                c.seconds
            )
        }
        End::Stopped(n) => {
            let not = if *n == 1 { "wasn't" } else { "weren't" };
            format!(
                "Stopped. {done_so_far}, {} {not} looked at any more.{stay}",
                count_text(*n)
            )
        }
        End::Broke(_) => format!("Stopped. {done_so_far}.{stay}"),
    }
}

/// What the result says below its first line: what became of the files, why it ended early, and
/// what is for the next clean.
pub fn cleaned_then(c: &Cleaned) -> Vec<String> {
    let mut out = Vec::new();
    match &c.end {
        End::Broke(Failed::NoRoom(drive)) => out.push(format!(
            "Mister Cleaner couldn't note what it does: {drive} is full."
        )),
        End::Broke(why) => out.push(reason(why)),
        End::Whole | End::Stopped(_) => {}
    }
    match c.how {
        _ if c.all.files + c.all.registry == 0 => {}
        How::Keep if c.all.files == 0 => {
            out.push("A small backup is kept, so you can undo.".into());
        }
        How::Keep => out.push("Kept, so you can undo. No space is free yet.".into()),
        How::DeleteNow => out.push(format!(
            "About {} freed. {NO_WAY_BACK}",
            size_text(c.all.bytes)
        )),
    }
    out.extend(OpenProgram::of(&c.items).iter().map(was_open));
    if c.rest > 0 {
        let (did, are) = if c.rest == 1 {
            ("didn't", "it is")
        } else {
            ("didn't", "they are")
        };
        out.push(format!(
            "{} {did} fit: {are} for the next clean.",
            files(c.rest)
        ));
    }
    out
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

/// An item's name in the result, with what stayed: "Temporary Files (9 stayed: 6 in use, 3 too
/// recent)".
pub fn item(i: &ItemCleaned) -> String {
    if let Some(p) = &i.open {
        let how = if p.background {
            "still running in the background"
        } else {
            "open"
        };
        let stayed = match p.files {
            0 => "nothing cleaned".into(),
            n => format!("{} stayed, {}", files(n), size_text(p.bytes)),
        };
        return format!("{} ({how}: {stayed})", i.label);
    }
    let left = stayed(&i.counts.left);
    if left.is_empty() {
        return i.label.clone();
    }
    let n: u64 = left.iter().map(|(_, n)| n).sum();
    let mut reasons: Vec<String> = left
        .iter()
        .take(ROW_REASONS)
        .map(|(w, n)| format!("{} {}", count_text(*n), why(*w)))
        .collect();
    if left.len() > ROW_REASONS {
        reasons.push("others".into());
    }
    format!(
        "{} ({} stayed: {})",
        i.label,
        count_text(n),
        reasons.join(", ")
    )
}

/// An order that wasn't started: only here nothing was changed.
pub fn failed(f: &Failed) -> String {
    format!("Nothing was changed. {}", reason(f))
}

/// Whether trying again may help.
pub fn again(f: &Failed) -> bool {
    *f != Failed::Raised
}

/// An order that ended early, or nobody knows how far it came.
pub fn unfinished(f: &Failed) -> Vec<String> {
    vec!["This couldn't be finished.".into(), reason(f)]
}

/// The list of the earlier cleans, when it couldn't be read.
pub fn list_unread(f: &Failed) -> String {
    let why = reason(f);
    format!("The list of cleans couldn't be read. {why} Press Past cleans to try again.")
}

/// The files of a clean, when they couldn't be read.
pub fn files_unread(f: &Failed) -> Vec<String> {
    vec![
        "The files of this clean couldn't be read.".into(),
        reason(f),
    ]
}

fn reason(f: &Failed) -> String {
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

/// What the start found, for the bar above the page.
pub fn found(f: Found) -> String {
    let said = match f.what {
        Cutoff::Clean { files: 0, .. } => {
            "The last clean was cut off (a crash or a power cut) before anything was cleaned."
                .into()
        }
        Cutoff::Clean { files: n, .. } => format!(
            "The last clean was cut off (a crash or a power cut). {} had been cleaned and can be \
             undone; the rest wasn't touched.",
            files(n)
        ),
        Cutoff::Undo { back, of, .. } => format!(
            "An undo was cut off (a crash or a power cut). {} of {} are back.",
            count_text(back),
            files(of)
        ),
        Cutoff::Deletion { files: n } => format!(
            "Mister Cleaner finished the deletion you had confirmed: {}.",
            files(n)
        ),
        Cutoff::Damage => "The list of kept files was damaged, most likely by a power cut. Mister \
                           Cleaner changed nothing and deletes nothing. What can still be read of \
                           it is in Past cleans."
            .into(),
    };
    match f.unsure {
        0 => said,
        1 => format!("{said} 1 file isn't as Mister Cleaner left it. It wasn't touched."),
        n => format!(
            "{said} {} aren't as Mister Cleaner left them. They weren't touched.",
            files(n)
        ),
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
        Fate::Stayed(w) => match w {
            Why::InUse => "Stayed: a program has it open",
            Why::Changed => "Stayed: changed after it was listed",
            Why::Gone => "It was gone already",
            Why::Denied => "Stayed: Windows doesn't allow it",
            Why::ReadOnly => "Stayed: it is marked read-only",
            Why::Cloud => "Stayed: it is kept in the cloud",
            Why::OtherDrive => "Stayed: on another drive, can't be kept",
            Why::Excluded => "Stayed: you excluded it",
            Why::NotEmpty => "Stayed: the folder isn't empty",
            Why::Refused => "Stayed: not a place Mister Cleaner cleans",
            Why::Recent => "Stayed: made or changed in the last 24 hours",
            Why::Rights => "Stayed: needs administrator rights",
            Why::Unread => "Stayed: nobody has checked this entry yet",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(files: u64, bytes: u64, registry: u64) -> Counts {
        Counts {
            files,
            bytes,
            registry,
            left: Vec::new(),
        }
    }

    #[test]
    fn the_question_and_its_button_have_the_number() {
        for (c, question_is, button_is) in [
            (
                counts(412, 2_180 << 20, 18),
                "Clean 412 files, about 2.1 GB?",
                "Clean 412 files",
            ),
            (
                counts(1, 4096, 0),
                "Clean 1 file, about 4.0 KB?",
                "Clean 1 file",
            ),
            (
                counts(200_000, 0, 0),
                "Clean 200,000 files, about 0 bytes?",
                "Clean 200,000 files",
            ),
            (
                counts(0, 0, 18),
                "Clean 18 registry entries?",
                "Clean 18 entries",
            ),
            (counts(0, 0, 1), "Clean 1 registry entry?", "Clean 1 entry"),
        ] {
            assert_eq!(question(&c), question_is);
            assert_eq!(clean_button(&c), button_is);
        }
    }

    #[test]
    fn a_day_has_its_month_by_name() {
        assert_eq!(day(Day { month: 12, day: 30 }), "30 December");
        assert_eq!(day(Day { month: 1, day: 1 }), "1 January");
        // Never a panic on a calendar's nonsense.
        assert_eq!(day(Day { month: 0, day: 3 }), "3");
        assert_eq!(day(Day { month: 13, day: 3 }), "3");
    }

    #[test]
    fn nothing_to_clean_says_why() {
        let mut c = counts(0, 0, 0);
        assert_eq!(nothing(&c), "Nothing to clean.");
        c.left = vec![(Why::ReadOnly, 3), (Why::Gone, 40), (Why::Recent, 6)];
        assert_eq!(
            nothing(&c),
            "Nothing to clean. 9 files stay: 6 too recent, 3 read-only."
        );
        c.left = vec![(Why::Rights, 1)];
        assert_eq!(
            nothing(&c),
            "Nothing to clean. 1 file stays: 1 needs administrator rights."
        );
    }

    /// The most frequent reasons have a line each, the others are counted; what went by itself
    /// didn't stay.
    #[test]
    fn at_most_four_reasons_have_a_line() {
        let left = [
            (Why::Rights, 34),
            (Why::Gone, 900),
            (Why::Recent, 1),
            (Why::Excluded, 0),
            (Why::ReadOnly, 12),
            (Why::Cloud, 5),
            (Why::OtherDrive, 2),
            (Why::Unread, 1200),
        ];
        let (lines, more) = stays(&left, false);
        assert_eq!(
            lines,
            [
                "1,200 files are from entries nobody has checked yet.",
                "34 files need administrator rights. That isn't possible yet.",
                "12 files are marked read-only.",
                "5 files are kept in the cloud (OneDrive and others).",
            ]
        );
        assert_eq!(more, 2);
        let (lines, more) = stays(&left, true);
        assert_eq!((lines.len(), more), (6, 0));
        assert_eq!(
            stays(&[(Why::Rights, 1)], false).0,
            ["1 file needs administrator rights. That isn't possible yet."]
        );
        assert_eq!(
            stays(&[(Why::Recent, 1)], false).0,
            ["1 file was made or changed in the last 24 hours."]
        );
        assert_eq!(stays(&[], false), (vec![], 0));
    }

    #[test]
    fn what_does_not_fit_is_said() {
        assert_eq!(
            rest(50_000, 13_120),
            "50,000 of 63,120 files now, the rest in the next clean."
        );
        assert_eq!(
            full(50_000),
            "Nothing was cleaned: 50,000 files from earlier cleans are still kept, and no more \
             fit. Put them back or delete them for good first."
        );
        assert!(full(1).contains("1 file from earlier cleans is still kept"));
    }

    #[test]
    fn an_open_program_says_what_stays() {
        let mut p = OpenProgram::new("Firefox", false);
        assert_eq!(
            open(&p),
            "Firefox is open: its files will be left. Close it to clean them too."
        );
        (p.files, p.bytes) = (1, 20 << 20);
        assert_eq!(
            open(&p),
            "Firefox is open: its files will be left (1 file, 20 MB). Close it to clean them too."
        );
    }

    /// Edge goes on without a window: it is never called open, before the clean or after it.
    #[test]
    fn a_program_without_a_window_is_never_called_open() {
        let edge = OpenProgram {
            files: 812,
            bytes: 340 << 20,
            ..OpenProgram::new("Microsoft Edge", true)
        };
        assert_eq!(
            open(&edge),
            "Microsoft Edge is still running in the background: its files will be left \
             (812 files, 340 MB)."
        );
        assert_eq!(
            was_open(&edge),
            "Microsoft Edge was still running in the background: its files were left \
             (812 files, 340 MB)."
        );
    }

    #[test]
    fn the_other_items_are_said_to_be_empty() {
        assert_eq!(
            others_empty(1),
            "The other ticked item has nothing to clean."
        );
        assert_eq!(
            others_empty(2),
            "The 2 other ticked items have nothing to clean."
        );
    }

    #[test]
    fn what_the_start_found_has_its_numbers() {
        let say = |what, unsure| found(Found { what, unsure });
        let clean = |files| Cutoff::Clean { clean: 5, files };
        assert_eq!(
            say(clean(212), 0),
            "The last clean was cut off (a crash or a power cut). 212 files had been cleaned and \
             can be undone; the rest wasn't touched."
        );
        assert!(!say(clean(0), 0).contains("undone"), "nothing to undo");
        assert!(
            say(clean(1), 1)
                .ends_with("1 file isn't as Mister Cleaner left it. It wasn't touched.")
        );
        let undo = Cutoff::Undo {
            clean: 4,
            back: 30,
            of: 88,
        };
        assert_eq!(
            say(undo, 3),
            "An undo was cut off (a crash or a power cut). 30 of 88 files are back. 3 files \
             aren't as Mister Cleaner left them. They weren't touched."
        );
        assert_eq!(
            say(Cutoff::Deletion { files: 40 }, 0),
            "Mister Cleaner finished the deletion you had confirmed: 40 files."
        );
        assert!(say(Cutoff::Damage, 0).contains("deletes nothing"));
    }

    #[test]
    fn two_losses_are_named_and_the_rest_counted() {
        let names: Vec<String> = ["Firefox cookies", "Chrome history", "Recent documents"]
            .map(String::from)
            .into();
        assert_eq!(loses(&names[..0]), (String::new(), 0));
        assert_eq!(loses(&names[..1]), ("Firefox cookies".into(), 0));
        assert_eq!(
            loses(&names[..2]),
            ("Firefox cookies and Chrome history".into(), 0)
        );
        assert_eq!(loses(&names), ("Firefox cookies, Chrome history".into(), 1));
    }

    fn done(files: u64, left: Vec<(Why, u64)>) -> Cleaned {
        Cleaned {
            all: Counts {
                left,
                ..counts(files, 2_180 << 20, 0)
            },
            seconds: 12.44,
            ..Cleaned::default()
        }
    }

    /// Kept files free nothing: "freed" is only said of deleted ones.
    #[test]
    fn a_result_says_freed_only_of_deleted_files() {
        let mut c = done(403, vec![(Why::InUse, 6), (Why::Recent, 3), (Why::Gone, 2)]);
        assert_eq!(
            cleaned(&c),
            "Cleaned: 403 files, 2.1 GB, in 12.4 s. 9 stayed."
        );
        assert_eq!(
            cleaned_then(&c),
            ["Kept, so you can undo. No space is free yet."]
        );
        c.how = How::DeleteNow;
        assert!(cleaned(&c).starts_with("Deleted: 403 files, 2.1 GB"));
        assert!(cleaned_then(&c)[0].starts_with("About 2.1 GB freed. Mister Cleaner can't undo"));
        for end in [End::Stopped(796), End::Broke(Failed::NoRoom("C:".into()))] {
            let kept = Cleaned {
                end,
                how: How::Keep,
                rest: 5,
                ..c.clone()
            };
            let said = format!("{} {}", cleaned(&kept), cleaned_then(&kept).join(" "));
            assert!(!said.contains("freed"), "{said}");
            assert!(said.contains("5 files didn't fit: they are for the next clean."));
        }
    }

    #[test]
    fn a_result_says_how_it_ended() {
        let mut c = done(1204, vec![]);
        c.end = End::Stopped(796);
        assert_eq!(
            cleaned(&c),
            "Stopped. 1,204 files were cleaned, 796 weren't looked at any more."
        );
        // Files went: whatever stopped it, never "nothing was changed".
        c.end = End::Broke(Failed::InUse);
        assert!(!cleaned_then(&c).concat().contains("changed"));
        c.end = End::Broke(Failed::NoRoom("C:".into()));
        assert_eq!(cleaned(&c), "Stopped. 1,204 files were cleaned.");
        assert_eq!(
            cleaned_then(&c)[0],
            "Mister Cleaner couldn't note what it does: C: is full."
        );
        let c = done(0, vec![(Why::InUse, 9)]);
        assert_eq!(cleaned(&c), "Nothing was cleaned. 9 stayed.");
        assert_eq!(cleaned_then(&c), [] as [&str; 0]);
        let mut c = done(0, vec![]);
        c.all.registry = 18;
        assert_eq!(cleaned(&c), "Cleaned: 18 registry entries, in 12.4 s.");
        assert_eq!(
            cleaned_then(&c),
            ["A small backup is kept, so you can undo."]
        );
    }

    #[test]
    fn an_item_says_what_stayed_of_it() {
        let mut i = ItemCleaned {
            label: "Temporary Files".into(),
            ..ItemCleaned::default()
        };
        assert_eq!(item(&i), "Temporary Files");
        i.counts.left = vec![(Why::Recent, 3), (Why::InUse, 6), (Why::Gone, 8)];
        assert_eq!(
            item(&i),
            "Temporary Files (9 stayed: 6 in use, 3 too recent)"
        );
        i.counts.left.extend([(Why::Cloud, 1), (Why::Denied, 1)]);
        assert_eq!(
            item(&i),
            "Temporary Files (11 stayed: 6 in use, 3 too recent, 1 in the cloud, others)"
        );
        let mut p = OpenProgram::new("Firefox", false);
        i.open = Some(p.clone());
        assert_eq!(item(&i), "Temporary Files (open: nothing cleaned)");
        (p.files, p.bytes, p.background) = (812, 340 << 20, true);
        i.open = Some(p);
        assert_eq!(
            item(&i),
            "Temporary Files (still running in the background: 812 files stayed, 340 MB)"
        );
    }

    /// Whatever the engine tells, the page has words for it, and each reason its own.
    #[test]
    fn every_reason_has_its_own_words() {
        use Why as W;
        let mut said: Vec<String> = [
            W::InUse,
            W::Changed,
            W::Gone,
            W::Denied,
            W::ReadOnly,
            W::Cloud,
            W::OtherDrive,
            W::Excluded,
            W::NotEmpty,
            W::Refused,
            W::Recent,
            W::Rights,
            W::Unread,
        ]
        .map(|w| fate(Fate::Stayed(w)).to_string())
        .to_vec();
        let kept = [
            Kept::Newer,
            Kept::Later,
            Kept::Missing,
            Kept::Denied,
            Kept::Unsafe,
            Kept::OtherAccount,
            Kept::Unknown,
            Kept::Cut,
        ];
        said.extend(kept.map(|why| {
            let b = PutBack {
                left: vec![(why, 2)],
                ..PutBack::default()
            };
            put_back(&b).pop().expect("a line for the reason")
        }));
        let all = said.len();
        assert!(said.iter().all(|s| !s.is_empty()));
        said.sort();
        said.dedup();
        assert_eq!(said.len(), all, "{said:#?}");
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

    /// Trying again can't help someone who started as administrator.
    #[test]
    fn only_a_raised_start_is_not_tried_again() {
        assert!(!again(&Failed::Raised) && again(&Failed::InUse) && again(&Failed::Busy));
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
