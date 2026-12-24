//! What Custom Clean says about a clean, in words: counts, reasons and days.

use super::{
    Cleaned, Counts, CutFile, Cutoff, Day, Deleted, End, Failed, Fate, Found, Goes, Held, How,
    ItemCleaned, Kept, Moment, NotDeleted, OpenProgram, Past, PastState, Progress, PutBack, Why,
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
pub fn question(c: &Counts, how: How) -> String {
    if c.files == 0 {
        return format!("{} {}?", does(how), all_of(c.held()));
    }
    let size = size_text(c.bytes);
    format!("{} {}, about {size}?", does(how), files(c.files))
}

fn does(how: How) -> &'static str {
    match how {
        How::Keep => "Clean",
        How::DeleteNow => "Delete",
    }
}

/// The button that starts it: "Clean 412 files", or "Delete 412 files".
pub fn clean_button(c: &Counts, how: How) -> String {
    match (c.files, c.registry) {
        (0, 0) => return format!("{} {}", does(how), empty_folders(c.folders)),
        (0, r) => return format!("{} {}", does(how), counted(r, "entry", "entries")),
        _ => {}
    }
    format!("{} {}", does(how), files(c.files))
}

/// "403 files", "18 registry entries", or both: never no files where there are entries.
pub fn amount(n: u64, registry: u64) -> String {
    all_of(Held {
        files: n,
        registry,
        ..Held::default()
    })
}

/// "403 files, 12 empty folders and 18 registry entries": each kind there is some of.
pub fn all_of(h: Held) -> String {
    let mut kinds = Vec::new();
    if h.files > 0 || !h.any() {
        kinds.push(files(h.files));
    }
    if h.folders > 0 {
        kinds.push(empty_folders(h.folders));
    }
    if h.registry > 0 {
        kinds.push(entries(h.registry));
    }
    let last = kinds.pop().unwrap_or_default();
    match kinds.len() {
        0 => last,
        _ => format!("{} and {last}", kinds.join(", ")),
    }
}

fn empty_folders(n: u64) -> String {
    counted(n, "empty folder", "empty folders")
}

/// An item's line in the question: "System - Temporary Files: 391 files, 1.9 GB".
pub fn goes(g: &Goes) -> String {
    let mut out = format!("{}: {}", g.label, all_of(g.what));
    if g.what.files > 0 {
        out.push_str(&format!(", {}", size_text(g.what.bytes)));
    }
    if !g.missing.is_empty() {
        out.push_str(&format!(", but not {} yet", g.missing.join(" or ")));
    }
    out + "."
}

/// In the question's first line, beside the button that shows every file.
pub fn listed(items: usize) -> String {
    format!("{}, listed below.", counted(items as u64, "item", "items"))
}

/// Emptied folders, beside files. `undo`: the clean can be undone.
pub fn folders_too(n: u64, undo: bool) -> String {
    let them = if n == 1 { "it" } else { "them" };
    let undo = if undo {
        format!(" An undo makes {them} again.")
    } else {
        String::new()
    };
    format!("{}.{undo}", empty_folders(n))
}

/// How far an order is: "1,204 of 2,018 done." Files, folders and registry entries are counted together,
/// so none is named.
pub fn progress(p: &Progress) -> String {
    format!("{} of {} done.", count_text(p.done), count_text(p.of))
}

/// "the backup of 18 registry entries"
fn backup(registry: u64) -> String {
    format!("the backup of {}", entries(registry))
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
        Why::NotEmpty => "not empty",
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

/// What stays, files and folders apart: [`Why::NotEmpty`] counts folders.
fn staying(left: &[(Why, u64)]) -> String {
    let of = |folder| {
        let some = left.iter().filter(|(w, _)| (*w == Why::NotEmpty) == folder);
        some.map(|(_, n)| n).sum()
    };
    match (of(false), of(true)) {
        (n, 0) => files(n),
        (0, f) => counted(f, "folder", "folders"),
        (n, f) => format!("{} and {}", files(n), counted(f, "folder", "folders")),
    }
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
        staying(&left),
        reasons.join(", ")
    )
}

/// The same when the look ended early: nobody knows that there is nothing.
pub const NOTHING_YET: &str = "Found nothing to clean, but not everything was looked at.";

/// In the question then.
pub const MORE: &str = "Not everything was looked at: there may be more for another clean.";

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
        Why::NotEmpty => {
            let (folder, are, it) = if one {
                ("folder", "isn't", "it stays")
            } else {
                ("folders", "aren't", "they stay")
            };
            return format!("{} {folder} {are} empty, so {it}.", count_text(n));
        }
        Why::Refused => format!("{is} in places Mister Cleaner doesn't clean."),
        Why::Recent => format!("{was} made or changed in the last 24 hours."),
        Why::Rights => format!("{needs} administrator rights. That isn't possible yet."),
        Why::Unread => format!("{is} from entries nobody has checked yet."),
    };
    format!("{} {rest}", files(n))
}

/// What stays because this version leaves databases whole; none when nothing does.
pub fn databases((n, bytes): (u64, u64)) -> Option<String> {
    let (belong, stay) = match n {
        0 => return None,
        1 => ("belongs to a database", "stays"),
        _ => ("belong to databases", "stay"),
    };
    Some(format!(
        "{} {belong} and {stay} ({}): this version leaves databases whole.",
        files(n),
        size_text(bytes)
    ))
}

/// Files of the question's number that Analyze doesn't list.
pub fn added(n: u64) -> String {
    let (belong, go) = if n == 1 {
        ("belongs", "goes")
    } else {
        ("belong", "go")
    };
    format!(
        "{} of these {belong} to a database that is cleaned, and {go} with it. Analyze doesn't list \
         such files.",
        count_text(n)
    )
}

/// What a clean says when nobody knows which ticked applications there are.
pub const APPS_UNKNOWN: &str = "Nothing was changed. Mister Cleaner couldn't find out which \
                                applications are installed, so it can't tell what you ticked of \
                                them. The log has the details.";

/// More files than fit: "50,000 of 63,120 files now, the rest in the next clean."
pub fn rest(now: u64, rest: u64) -> String {
    format!(
        "{} of {} now, the rest in the next clean.",
        count_text(now),
        files(now + rest)
    )
}

/// Not one more file fits. `deletes`: a clean can be deleted for good. Room comes back only with a
/// whole clean: the record tells of each of its files until then.
pub fn full(held: u64, deletes: bool) -> String {
    let or = if deletes { " or deleted for good" } else { "" };
    format!(
        "Nothing was cleaned: no more files fit. Earlier cleans take up {}. A clean gives its places \
         back once all of it is undone{or}.",
        counted(held, "place", "places")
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

/// The most reasons behind an item's name.
const ROW_REASONS: usize = 3;

fn went(c: &Counts) -> String {
    all_of(c.held())
}

fn stayed_count(c: &Counts) -> u64 {
    stayed(&c.left).iter().map(|(_, n)| n).sum()
}

/// The result's first line.
pub fn cleaned(c: &Cleaned) -> String {
    // Of one that couldn't delete all of it, not all is deleted.
    let done = if c.clean.is_some() || c.how == How::Keep {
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
    let stay = match stayed_count(&c.all) + running + c.skipped {
        0 => String::new(),
        n => format!(" {} stayed.", count_text(n)),
    };
    if c.how == How::DeleteNow && c.kept.any() {
        let gone = c.all.held().without(c.kept);
        let gone = match gone.any() {
            true => format!("Deleted for good: {}", all_of(gone)),
            false => "Nothing was deleted for good".into(),
        };
        let (is, more) = if c.kept.one() {
            ("is", "it")
        } else {
            ("are", "they")
        };
        return format!(
            "Stopped. {gone}. {} {is} still kept, and {more} can be undone.{stay}",
            all_of(c.kept)
        );
    }
    let none = !c.all.any();
    // Begun on, or not known: then nobody may say that nothing was cleaned.
    let begun = c.half > 0 || c.unknown.any();
    let verb = if c.all.held().one() { "was" } else { "were" };
    let done_so_far = if none && begun {
        "Nothing was cleaned for certain".to_string()
    } else if none {
        "Nothing was cleaned".to_string()
    } else {
        format!("{} {verb} {}", went(&c.all), done.to_lowercase())
    };
    match &c.end {
        End::Whole if none => format!("{done_so_far}.{stay}"),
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
        End::Stopped(rest) | End::Broke { rest, .. } if rest.any() => {
            format!(
                "Stopped. {done_so_far}, {} looked at any more.{stay}",
                were_not(*rest)
            )
        }
        End::Stopped(_) | End::Broke { .. } => format!("Stopped. {done_so_far}.{stay}"),
    }
}

/// "796 files weren't", "1 file wasn't"
fn were_not(h: Held) -> String {
    let not = if h.files + h.registry == 1 {
        "wasn't"
    } else {
        "weren't"
    };
    format!("{} {not}", amount(h.files, h.registry))
}

/// What a stopped undo or deletion didn't begin.
fn not_begun(rest: Held) -> String {
    let (it, is) = if rest.files + rest.registry == 1 {
        ("it", "is")
    } else {
        ("they", "are")
    };
    format!(
        "{} begun: {it} {is} still kept, and can be undone.",
        were_not(rest)
    )
}

/// What the result says below its first line: what became of the files, why it ended early, and
/// what is for the next clean.
pub fn cleaned_then(c: &Cleaned) -> Vec<String> {
    let mut out = Vec::new();
    match &c.end {
        End::Broke {
            why: Failed::NoRoom(drive),
            ..
        } => out.push(format!(
            "Mister Cleaner couldn't note what it does: {drive} is full."
        )),
        End::Broke { why, .. } => out.push(reason(why)),
        End::Whole | End::Stopped(_) => {}
    }
    match c.how {
        _ if !c.all.any() => {}
        How::DeleteNow if c.kept.any() => {
            let gone = c.all.held().without(c.kept);
            out.push(format!("About {} freed.", size_text(gone.bytes)));
        }
        How::Keep if c.all.files + c.all.registry == 0 => {
            out.push("An undo makes the folders again.".into());
        }
        How::Keep if c.all.files == 0 => {
            out.push("A small backup is kept, so you can undo.".into());
        }
        How::Keep => out.push("Kept, so you can undo. No space is free yet.".into()),
        // What is left, and whether it can be undone, is in the list.
        How::DeleteNow if c.clean.is_some() => {
            out.push("Not all of it could be deleted for good.".into());
        }
        How::DeleteNow => out.push(format!(
            "About {} freed. {NO_WAY_BACK}",
            size_text(c.all.bytes)
        )),
    }
    if c.unknown.any() {
        let (them, are) = if c.unknown.one() {
            ("it", "it is")
        } else {
            ("them", "they are")
        };
        out.push(format!(
            "What became of {} isn't known: an undo leaves {them} as {are}.",
            all_of(c.unknown)
        ));
    }
    match c.half {
        0 => {}
        1 => out.push("1 registry key was left half done, and its backup is kept.".into()),
        n => out.push(format!(
            "{} registry keys were left half done, and their backup is kept.",
            count_text(n)
        )),
    }
    if c.skipped > 0 {
        let (had, stay) = if c.skipped == 1 {
            ("it had", "stays")
        } else {
            ("they had", "stay")
        };
        out.push(format!(
            "{} {stay}, as {had} changed since the look.",
            entries(c.skipped)
        ));
    }
    out.extend(OpenProgram::of(&c.items).iter().map(was_open));
    out.extend(databases(c.databases));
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

/// What a deletion for good can't promise of registry entries, whose old data was in the record.
pub const OLD_RECORD: &str = "If Mister Cleaner's own record was damaged once, the copy it kept \
                              of that record may still hold old registry data.";

/// "Deleting the 403 kept files frees about 2.1 GB.", beside buttons of which only one frees anything.
pub fn deleting_frees(h: Held) -> String {
    let kept = match h.files {
        0 => return format!("Deleting takes {}.", backup(h.registry)),
        1 => "the kept file".into(),
        n => format!("the {} kept files", count_text(n)),
    };
    let frees = format!("Deleting {kept} frees about {}.", size_text(h.bytes));
    match h.registry {
        0 => frees,
        n => format!("{frees} {}", goes_too(n)),
    }
}

/// The same where nothing is deleted for good: what is kept takes its room.
pub fn still_kept(h: Held) -> String {
    let takes = match h.files {
        0 => return format!("The backup of {} is kept.", entries(h.registry)),
        1 => "The kept file still takes".into(),
        n => format!("The {} kept files still take", count_text(n)),
    };
    let takes = format!("{takes} about {}.", size_text(h.bytes));
    match h.registry {
        0 => takes,
        n => format!("{takes} The backup of {} is kept too.", entries(n)),
    }
}

fn goes_too(registry: u64) -> String {
    format!("The backup of {} goes too.", entries(registry))
}

/// What the question says before what is kept is deleted for good.
pub fn deleting_says(h: Held) -> Vec<String> {
    let mut out = Vec::new();
    if h.files > 0 {
        out.push(format!("This frees about {}.", size_text(h.bytes)));
        // Without files the title has them already.
        if h.registry > 0 {
            out.push(goes_too(h.registry));
        }
    }
    out.push(NO_WAY_BACK.into());
    if h.registry > 0 {
        out.push(OLD_RECORD.into());
    }
    out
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
    let not_yet = match &i.missing[..] {
        [] => String::new(),
        some => format!(" (not built yet: {})", some.join(", ")),
    };
    let left = stayed(&i.counts.left);
    if left.is_empty() {
        return format!("{}{not_yet}", i.label);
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
        "{} ({} stayed: {}){not_yet}",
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
    !matches!(
        f,
        Failed::Raised | Failed::Damaged | Failed::NewerRecord | Failed::Restart
    )
}

/// An order that ended early, or nobody knows how far it came.
pub fn unfinished(f: &Failed) -> Vec<String> {
    vec!["This couldn't be finished.".into(), reason(f)]
}

/// The list of the earlier cleans, when it couldn't be read.
pub fn list_unread(f: &Failed) -> String {
    let why = reason(f);
    let then = if again(f) {
        " Press Past cleans to try again."
    } else {
        ""
    };
    format!("The list of cleans couldn't be read. {why}{then}")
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
        Failed::TooMany => {
            "Other cleans took the places for kept files meanwhile. A new look counts \
                            what still fits."
                .into()
        }
        Failed::Unwritten => {
            "Mister Cleaner can't write its own record of what it moves, and without \
                              it nothing could be undone."
                .into()
        }
        Failed::Damaged => "Mister Cleaner's own record of what it moved is damaged, so it moves \
                            nothing more. What it kept is still there; the log has the details."
            .into(),
        Failed::NewerRecord => {
            "A newer Mister Cleaner wrote the record of what is moved. Use that \
                                one."
                .into()
        }
        Failed::Restart => {
            "Mister Cleaner lost track of its own record. Close it and start it again: \
                            then it reads what was really done."
                .into()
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

/// What can still be done with an earlier clean, and what can't any more.
pub fn state_of(p: &Past) -> String {
    let mut out = state(p.state);
    if p.gone.any() {
        let copy = if p.gone.one() { "its" } else { "their" };
        out.push_str(&format!(
            "; {} can't come back: {copy} kept copy is gone",
            all_of(p.gone)
        ));
    }
    if p.unsure.any() {
        out.push_str(&format!(
            "; what became of {} isn't known",
            all_of(p.unsure)
        ));
    }
    out
}

fn state(s: PastState) -> String {
    let still = |h: Held| {
        let are = if h.one() { "is" } else { "are" };
        format!("{} {are} still kept", all_of(h))
    };
    match s {
        PastState::Kept => "can be undone".into(),
        PastState::PartlyUndone(h) => format!("partly undone: {}", still(h)),
        PastState::PartlyDeleted { kept, stuck } => {
            let mut left = Vec::new();
            if kept.any() {
                left.push(still(kept));
            }
            if stuck.any() {
                left.push(format!("{} couldn't be deleted yet", all_of(stuck)));
            }
            format!("partly deleted: {}", left.join(", "))
        }
        PastState::Undone => "undone".into(),
        PastState::Deleted => "deleted, can't be undone".into(),
    }
}

/// It can't be said to stay kept: its copy is gone, or nobody knows what became of it.
fn lost(why: Kept) -> bool {
    matches!(why, Kept::Missing | Kept::Unknown)
}

/// So many of one kind that an undo was about: those that are back, that stay kept, and the others.
fn undone(back: u64, left: &[(Kept, u64)]) -> (u64, u64, u64) {
    let count = |gone: bool| -> u64 {
        let of = |(why, n): &(Kept, u64)| (gone == lost(*why)).then_some(*n);
        left.iter().filter_map(of).sum()
    };
    let (stay, gone) = (count(false), count(true));
    (back + stay + gone, stay, gone)
}

/// What an undo did: a line, then one for each reason a file or a registry entry stays kept, and one
/// for those of which that can't be said, last.
pub fn put_back(b: &PutBack) -> Vec<String> {
    let (all, stay, gone) = undone(b.files, &b.left);
    let (all_entries, stay_entries, gone_entries) = undone(b.registry, &b.left_registry);
    let mut out = vec![if b.rest.any() {
        let back = amount(b.files, b.registry);
        match b.files + b.registry {
            0 => "Stopped. Nothing was put back.".into(),
            1 => format!("Stopped. {back} is back."),
            _ => format!("Stopped. {back} are back."),
        }
    } else if all + all_entries + b.folders == 0 {
        "There was nothing to put back.".into()
    } else if stay + gone + stay_entries + gone_entries == 0 {
        let all = Held {
            files: all,
            registry: all_entries,
            folders: b.folders,
            ..Held::default()
        };
        let (are, they) = if all.one() {
            ("is", "it was")
        } else {
            ("are", "they were")
        };
        format!("Undone: {} {are} back where {they}.", all_of(all))
    } else {
        let kept = match stay + stay_entries {
            0 => String::new(),
            1 => " 1 stays kept:".into(),
            n => format!(" {} stay kept:", count_text(n)),
        };
        let of = |n: u64, all: String| format!("{} of {all}", count_text(n));
        let back = match (all, all_entries) {
            (n, 0) => of(b.files, files(n)),
            (0, r) => of(b.registry, entries(r)),
            (n, r) => format!(
                "{} and {}",
                of(b.files, files(n)),
                of(b.registry, entries(r))
            ),
        };
        format!("{back} are back.{kept}")
    }];
    out.extend(b.rest.any().then(|| not_begun(b.rest)));
    // Those that don't stay kept come last.
    let of = |left: &[(Kept, u64)], registry| -> Vec<(Kept, u64, bool)> {
        let some = left.iter().filter(|(_, n)| *n > 0);
        some.map(|(why, n)| (*why, *n, registry)).collect()
    };
    let mut left = of(&b.left, false);
    left.extend(of(&b.left_registry, true));
    left.sort_by_key(|(why, ..)| lost(*why));
    out.extend(left.into_iter().map(|(why, n, registry)| {
        let what = if registry { entries(n) } else { files(n) };
        let why = match why {
            Kept::Newer if registry => "changed since",
            Kept::Newer => "a newer file is in its place",
            Kept::Later if registry => "a later clean took the same entry: undo that one first",
            Kept::Later => "a later clean took the same file: undo that one first",
            Kept::Missing if registry => {
                return format!("{what} can't come back: the backup is gone.");
            }
            Kept::Missing => return format!("{what} can't come back: the kept copy is gone."),
            Kept::Denied => "Windows doesn't allow it",
            Kept::Unsafe if registry => "its place isn't safe any more",
            Kept::Unsafe => "its folder isn't safe any more",
            Kept::OtherAccount => "it belongs to another account",
            Kept::Unknown => {
                "what became of it when the PC or Mister Cleaner stopped isn't known, so it isn't \
                 put back"
            }
            Kept::Half => {
                "Mister Cleaner was cut off in the middle of it; its backup is kept, and something \
                 may have been written there since"
            }
            Kept::Cut => {
                "being put back when the PC or Mister Cleaner stopped; the kept copy is whole"
            }
        };
        format!("{what}: {why}.")
    }));
    out
}

/// How many of these are files, and how many registry entries.
fn kinds(cut: &[CutFile]) -> (u64, u64) {
    let registry = cut.iter().filter(|f| f.registry).count() as u64;
    (cut.len() as u64 - registry, registry)
}

/// The question before something is put back over what is in its place: its title and button.
pub fn anyway_question(cut: &[CutFile]) -> (String, String) {
    let (n, registry) = kinds(cut);
    let all = amount(n, registry);
    (format!("Put {all} back anyway?"), format!("Put {all} back"))
}

/// What that question says, before it names them.
pub fn anyway(all: &[CutFile]) -> Vec<String> {
    // Nobody can say whether what is there now is half of the kept file or another program's.
    let (they, them) = if all.len() == 1 {
        ("it", "it")
    } else {
        ("they", "them")
    };
    let what = match kinds(all) {
        (1, 0) => "this file was",
        (0, 1) => "this registry entry was",
        (_, 0) => "these files were",
        (0, _) => "these registry entries were",
        _ => "these were",
    };
    vec![
        format!(
            "The PC or Mister Cleaner stopped while {what} being put back, so {they} may be \
             incomplete. Mister Cleaner still has {them} whole."
        ),
        format!("What is in {them} now is replaced, with all that was written there since then:"),
    ]
}

/// "30 of 88 files and 2 of 18 registry entries"
fn back_of(back: Held, of: Held) -> String {
    let part = |n, all| format!("{} of {all}", count_text(n));
    let entries = part(back.registry, entries(of.registry));
    match (of.files, of.registry) {
        (n, 0) => part(back.files, files(n)),
        (0, _) => entries,
        (n, _) => format!("{} and {entries}", part(back.files, files(n))),
    }
}

/// While the window waits very long for an order to end.
pub const CLOSE_AGAIN: &str = "This takes long. Close the window again and it closes at once: the next \
                               start settles what is cut off.";

/// What the start found, for the bar above the page.
pub fn found(f: Found) -> String {
    const BY: &str = "(a crash, a power cut or a forced end)";
    let said = match f.what {
        Cutoff::Clean {
            files: 0,
            registry: 0,
            ..
        } => format!("A clean was cut off {BY} before anything was cleaned."),
        Cutoff::Clean {
            files: n, registry, ..
        } => format!(
            "A clean was cut off {BY}. {} had been cleaned, {} still kept and can be undone.",
            amount(n, registry),
            if n + registry == 1 { "is" } else { "are" }
        ),
        Cutoff::Undo { back, of, .. } => {
            format!("An undo was cut off {BY}. {} are back.", back_of(back, of))
        }
        Cutoff::Deletion {
            gone: h,
            rest,
            stuck,
            ..
        } if rest.any() || stuck.any() => {
            let is = |h: Held| if h.one() { "is" } else { "are" };
            let mut said = format!("A deletion was cut off {BY}.");
            if h.takes_room() {
                let what = gone(h.files, h.registry);
                said.push_str(&format!(" {what} {} gone for good.", is(h)));
            }
            if stuck.any() {
                let it = if stuck.one() { "it" } else { "them" };
                said.push_str(&format!(
                    " {} couldn't be deleted yet, and can't be undone any more: a program may have \
                     {it} open. Try again in Past cleans.",
                    all_of(stuck)
                ));
            }
            if rest.any() {
                let it = if rest.one() { "it" } else { "they" };
                said.push_str(&format!(
                    " {} {} still kept: {it} can be undone or deleted in Past cleans.",
                    all_of(rest),
                    is(rest)
                ));
            }
            said
        }
        Cutoff::Deletion { gone: h, .. } => format!(
            "A deletion was cut off {BY}. Mister Cleaner finished it for this clean: {}.",
            gone(h.files, h.registry)
        ),
        Cutoff::Damage => "The list of kept files was damaged, most likely by a power cut. Mister \
                           Cleaner changed nothing and deletes nothing. What can still be read of \
                           it is in Past cleans."
            .into(),
        Cutoff::Newer => "A newer Mister Cleaner wrote the list of kept files, and this one can't \
                          read it. It cleans and undoes nothing: use the newer one."
            .into(),
    };
    let half = match f.half {
        0 => String::new(),
        1 => " 1 registry key was left half done, and its backup is still kept.".into(),
        n => format!(
            " {} registry keys were left half done, and their backup is still kept.",
            count_text(n)
        ),
    };
    let unsure = match f.unsure {
        0 => String::new(),
        1 => " 1 file isn't as Mister Cleaner left it. It wasn't touched.".into(),
        n => format!(
            " {} aren't as Mister Cleaner left them. They weren't touched.",
            files(n)
        ),
    };
    said + &half + &unsure
}

/// What a deletion for good did: a line, then one for each reason something is still there, with
/// whether it can be undone.
pub fn deleted(d: &Deleted) -> Vec<String> {
    let mut out = vec![deleted_first(d)];
    if d.rest.any() {
        out[0].insert_str(0, "Stopped. ");
        out.push(not_begun(d.rest));
    }
    out.extend(d.left.iter().filter(|(_, n)| *n > 0).map(|(w, n)| {
        let why = match w {
            NotDeleted::InUse => "a program has it open",
            NotDeleted::Denied => "Windows doesn't allow it",
            NotDeleted::Unknown => "Windows couldn't say that it is gone for good",
            NotDeleted::Unsettled => {
                "what became of it when the PC or Mister Cleaner stopped isn't known"
            }
        };
        format!("{} {}: {why}.", count_text(*n), became(*w, *n))
    }));
    if d.still_told {
        out.push(STILL_TOLD.into());
    }
    if d.left.iter().any(|(w, n)| w.begun() && *n > 0) {
        out.push("\"Delete for good now\" tries again what couldn't be deleted.".into());
    }
    out
}

/// "40 files and the backup of 18 registry entries"
fn gone(n: u64, registry: u64) -> String {
    match (n, registry) {
        (n, 0) => files(n),
        (0, r) => backup(r),
        (n, r) => format!("{} and {}", files(n), backup(r)),
    }
}

/// Of registry entries that were deleted while something of their clean wasn't.
const STILL_TOLD: &str = "What the deleted registry entries held is still in Mister Cleaner's own \
                          record. It goes when the rest of that clean is deleted.";

/// What so many that weren't deleted are now.
fn became(why: NotDeleted, n: u64) -> &'static str {
    match (why.begun(), n) {
        (true, _) => "couldn't be deleted yet, and can't be undone any more",
        (false, 1) => "isn't deleted, and an undo doesn't put it back either",
        (false, _) => "aren't deleted, and an undo doesn't put them back either",
    }
}

fn deleted_first(d: &Deleted) -> String {
    let what = gone(d.files, d.registry);
    match (d.files, d.registry) {
        (0, 0) => "Nothing was deleted.".into(),
        (0, _) => format!("Deleted: {what}."),
        _ => format!("Deleted: {what}, about {} freed.", size_text(d.bytes)),
    }
}

/// The question before what so many cleans keep is deleted for good, and its button.
pub fn delete_question(h: Held, cleans: usize) -> (String, String) {
    let of = match cleans {
        0 | 1 => String::new(),
        c => format!(" of {} cleans", count_text(c as u64)),
    };
    if h.files == 0 {
        return (
            format!("Delete {}{of} for good?", backup(h.registry)),
            "Delete the backup".into(),
        );
    }
    let kept = if h.files == 1 {
        "kept file"
    } else {
        "kept files"
    };
    (
        format!("Delete {} {kept}{of} for good?", count_text(h.files)),
        format!("Delete {}", files(h.files)),
    )
}

/// Which clean the question is about, and what a deletion takes of it: "Cleaned: 15 December, 09:10
/// (88 files, 14 MB)."
pub fn which(p: &Past) -> String {
    let h = deletable(p);
    let mut what = all_of(h);
    if h.files > 0 {
        what.push_str(&format!(", {}", size_text(h.bytes)));
    }
    format!("Cleaned: {} ({what}).", moment(p.at))
}

/// Beside what a deletion would take of the selected cleans: that these can't be undone.
pub fn only_deletable(stuck: Held) -> String {
    let n = stuck.files + stuck.registry;
    let it = if n == 1 { "it" } else { "them" };
    format!(
        "{} can't be undone any more, as deleting {it} was begun.",
        amount(stuck.files, stuck.registry)
    )
}

/// What a deletion for good failed at in `past`: only another one can take it.
pub fn stuck(p: &Past) -> Held {
    match p.state {
        PastState::PartlyDeleted { stuck, .. } => stuck,
        _ => Held::default(),
    }
}

/// What a deletion takes of `past`: of an emptied folder nothing is kept.
pub fn deletable(p: &Past) -> Held {
    Held {
        folders: 0,
        ..held(p).and(stuck(p))
    }
}

/// What is still kept of `past`: what an undo puts back.
pub fn held(p: &Past) -> Held {
    match p.state {
        PastState::PartlyUndone(h) | PastState::PartlyDeleted { kept: h, .. } => h,
        PastState::Kept => Held {
            files: p.files,
            bytes: p.bytes,
            registry: p.registry,
            folders: p.folders,
        }
        .without(p.gone.and(p.unsure)),
        PastState::Undone | PastState::Deleted => Held::default(),
    }
}

/// What became of a file.
pub fn fate(f: Fate) -> &'static str {
    match f {
        Fate::Kept => "Kept",
        Fate::Deleted => "Deleted",
        Fate::Stuck => "Not deleted yet, can't be undone",
        Fate::Back => "Back where it was",
        Fate::Goes => "Goes",
        Fate::Stayed(w) => match w {
            Why::InUse => "Stayed: a program has it open",
            Why::Changed => "Stayed: changed after it was listed",
            Why::Gone => "It was gone already",
            Why::Denied => "Stayed: Windows doesn't allow it",
            Why::ReadOnly => "Stayed: it is marked read-only",
            Why::Cloud => "Stayed: it is kept in the cloud",
            Why::OtherDrive => "Stayed: on another drive, can't be kept",
            Why::Excluded => "Stayed: you excluded it",
            Why::NotEmpty => "Stayed: it isn't empty",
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
            ..Counts::default()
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
            assert_eq!(question(&c, How::Keep), question_is);
            assert_eq!(
                question(&c, How::DeleteNow),
                question_is.replace("Clean", "Delete")
            );
            assert_eq!(clean_button(&c, How::Keep), button_is);
            assert_eq!(
                clean_button(&c, How::DeleteNow),
                button_is.replace("Clean", "Delete")
            );
        }
    }

    fn held(files: u64, bytes: u64, registry: u64) -> Held {
        Held {
            files,
            bytes,
            registry,
            folders: 0,
        }
    }

    /// A clean of registry entries is told as one, everywhere: never as no files.
    #[test]
    fn registry_entries_are_counted_as_files_are() {
        let some = held(212, 96 << 20, 18);
        let only = held(0, 0, 18);
        let back = |files, registry, left: &[(Kept, u64)]| {
            put_back(&PutBack {
                files,
                registry,
                left_registry: left.to_vec(),
                ..PutBack::default()
            })
        };
        assert_eq!(
            back(0, 18, &[]),
            ["Undone: 18 registry entries are back where they were."]
        );
        assert_eq!(
            back(212, 1, &[]),
            ["Undone: 212 files and 1 registry entry are back where they were."]
        );
        assert_eq!(
            back(0, 15, &[(Kept::Newer, 2), (Kept::Missing, 1)]),
            [
                "15 of 18 registry entries are back. 2 stay kept:",
                "2 registry entries: changed since.",
                "1 registry entry can't come back: the backup is gone.",
            ]
        );
        assert_eq!(
            back(212, 17, &[(Kept::Later, 1)])[0],
            "212 of 212 files and 17 of 18 registry entries are back. 1 stays kept:"
        );
        assert_eq!(back(0, 0, &[]), ["There was nothing to put back."]);
        assert_eq!(
            state(PastState::PartlyUndone(only)),
            "partly undone: 18 registry entries are still kept"
        );
        assert_eq!(
            state(PastState::PartlyUndone(held(0, 0, 1))),
            "partly undone: 1 registry entry is still kept"
        );
        assert_eq!(
            delete_question(only, 1),
            (
                "Delete the backup of 18 registry entries for good?".into(),
                "Delete the backup".into()
            )
        );
        assert_eq!(delete_question(some, 1).1, "Delete 212 files");
        assert_eq!(
            deleting_says(some),
            [
                "This frees about 96 MB.",
                "The backup of 18 registry entries goes too.",
                NO_WAY_BACK,
                OLD_RECORD
            ]
        );
        assert_eq!(deleting_says(only), [NO_WAY_BACK, OLD_RECORD]);
        assert_eq!(deleting_says(held(2, 9, 0)).last().unwrap(), NO_WAY_BACK);
        assert_eq!(
            deleting_frees(some),
            "Deleting the 212 kept files frees about 96 MB. The backup of 18 registry entries goes \
             too."
        );
        assert_eq!(
            deleting_frees(only),
            "Deleting takes the backup of 18 registry entries."
        );
        let gone = |h: Held| {
            deleted(&Deleted {
                files: h.files,
                bytes: h.bytes,
                registry: h.registry,
                ..Deleted::default()
            })
            .concat()
        };
        assert_eq!(gone(only), "Deleted: the backup of 18 registry entries.");
        assert_eq!(
            gone(some),
            "Deleted: 212 files and the backup of 18 registry entries, about 96 MB freed."
        );
        let key = |registry| CutFile {
            clean: 1,
            id: 1,
            path: r"HKEY_CURRENT_USER\Software\Example".into(),
            registry,
        };
        assert_eq!(
            anyway_question(&[key(true)]).0,
            "Put 1 registry entry back anyway?"
        );
        assert_eq!(
            anyway_question(&[key(true), key(false)]).1,
            "Put 1 file and 1 registry entry back"
        );
        assert!(!anyway(&[key(true)]).concat().contains("file"));
    }

    /// What can't come back, or that nobody knows about, is told in the list as well, and isn't
    /// counted as kept: not after the undo, and not for ever after.
    #[test]
    fn what_is_lost_or_not_known_is_not_said_to_be_kept() {
        let past = |state, gone, unsure| Past {
            files: 10,
            bytes: 100,
            state,
            gone: held(gone, 0, 0),
            unsure: held(unsure, 0, 0),
            ..Past::default()
        };
        let kept = past(PastState::Kept, 1, 2);
        assert_eq!(super::held(&kept).files, 7);
        assert_eq!(
            state_of(&kept),
            "can be undone; 1 file can't come back: its kept copy is gone; what became of 2 files \
             isn't known"
        );
        let undone = past(PastState::Undone, 0, 1);
        assert_eq!(
            state_of(&undone),
            "undone; what became of 1 file isn't known"
        );
        assert!(!super::held(&undone).any() && !undone.state.deletable());
        let said = put_back(&PutBack {
            files: 6,
            left: vec![(Kept::Unknown, 2), (Kept::Missing, 1), (Kept::Denied, 1)],
            ..PutBack::default()
        });
        assert_eq!(said[0], "6 of 10 files are back. 1 stays kept:");
        assert!(
            said[2].starts_with("2 files: what became of it"),
            "{said:?}"
        );
        assert!(!said.concat().contains("started again"), "{said:?}");
    }

    /// An emptied folder is put back too, and none is left out of the numbers.
    #[test]
    fn empty_folders_are_counted() {
        let some = |files, folders, registry| Held {
            files,
            folders,
            registry,
            ..Held::default()
        };
        assert_eq!(all_of(some(0, 0, 0)), "0 files");
        assert_eq!(all_of(some(0, 1, 0)), "1 empty folder");
        assert_eq!(all_of(some(3, 0, 1)), "3 files and 1 registry entry");
        assert_eq!(
            all_of(some(3, 2, 1)),
            "3 files, 2 empty folders and 1 registry entry"
        );
        let back = |files, folders| {
            put_back(&PutBack {
                files,
                folders,
                ..PutBack::default()
            })
        };
        assert_eq!(back(0, 1), ["Undone: 1 empty folder is back where it was."]);
        assert_eq!(
            back(4, 2),
            ["Undone: 4 files and 2 empty folders are back where they were."]
        );
        let folders = PastState::PartlyUndone(some(0, 2, 0));
        assert!(folders.held() && !folders.deletable(), "nothing to delete");
    }

    /// Several cleans have one bar: what the engine tells of the second goes on from the first.
    #[test]
    fn several_cleans_have_one_count() {
        let p = |done, of| Progress {
            done,
            of,
            ..Progress::default()
        };
        let told = [(p(200, 212), 0), (p(0, 88), 212), (p(88, 88), 212)];
        let all = told.map(|(p, before)| p.within(before, 300).fraction());
        assert!(all.is_sorted(), "{all:?}");
        assert_eq!(all[2], 1.0);
        assert_eq!(progress(&p(40, 88).within(212, 300)), "252 of 300 done.");
    }

    /// What of deleted registry entries is still in the record is said.
    #[test]
    fn old_registry_data_that_is_still_there_is_told() {
        let said = |still_told| {
            deleted(&Deleted {
                registry: 7,
                still_told,
                ..Deleted::default()
            })
        };
        assert!(said(true).contains(&STILL_TOLD.to_owned()));
        assert!(!said(false).contains(&STILL_TOLD.to_owned()));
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

    /// A folder that isn't empty stays itself: no file is said to stay for it.
    #[test]
    fn folders_are_not_told_as_files() {
        let left = [(Why::NotEmpty, 3), (Why::Recent, 6)];
        assert_eq!(
            stays(&left, false).0,
            [
                "6 files were made or changed in the last 24 hours.",
                "3 folders aren't empty, so they stay."
            ]
        );
        let c = |left: &[(Why, u64)]| Counts {
            left: left.to_vec(),
            ..Counts::default()
        };
        assert_eq!(
            nothing(&c(&left)),
            "Nothing to clean. 6 files and 3 folders stay: 6 too recent, 3 not empty."
        );
        assert_eq!(
            nothing(&c(&[(Why::NotEmpty, 1)])),
            "Nothing to clean. 1 folder stays: 1 not empty."
        );
        let folders = Counts {
            folders: 4,
            ..Counts::default()
        };
        assert_eq!(question(&folders, How::Keep), "Clean 4 empty folders?");
        assert_eq!(clean_button(&folders, How::Keep), "Clean 4 empty folders");
    }

    /// What is left of an item after the clean is in its line, before and after.
    #[test]
    fn a_partly_built_item_says_what_stays() {
        let missing = vec!["the cookies themselves"];
        let g = Goes {
            label: "Google Chrome - Cookies".into(),
            what: held(2, 4 << 20, 0),
            missing: missing.clone(),
        };
        assert_eq!(
            goes(&g),
            "Google Chrome - Cookies: 2 files, 4.0 MB, but not the cookies themselves yet."
        );
        let i = ItemCleaned {
            label: "Google Chrome - Cookies".into(),
            missing,
            ..ItemCleaned::default()
        };
        assert_eq!(
            item(&i),
            "Google Chrome - Cookies (not built yet: the cookies themselves)"
        );
    }

    /// Stopped in the middle of deleting: both numbers, and an undo only for what is kept.
    #[test]
    fn a_deletion_stopped_in_the_middle_has_both_numbers() {
        let mut c = done(403, vec![]);
        (c.how, c.clean) = (How::DeleteNow, Some(9));
        c.end = End::Stopped(Held::default());
        c.kept = held(203, 1_000 << 20, 18);
        assert_eq!(
            cleaned(&c),
            "Stopped. Deleted for good: 200 files. 203 files and 18 registry entries are still \
             kept, and they can be undone."
        );
        assert_eq!(cleaned_then(&c), ["About 1.2 GB freed."]);
    }

    /// A clean that went to its end may have done nothing, or not know what it did. What is said comes
    /// from the numbers, in each mixture of them.
    #[test]
    fn going_to_the_end_is_not_having_cleaned() {
        let say = |c: &Cleaned| format!("{} {}", cleaned(c), cleaned_then(c).join(" "));
        // All skipped, the registry without a reason.
        let mut c = done(0, vec![(Why::Changed, 391)]);
        c.skipped = 18;
        assert_eq!(cleaned(&c), "Nothing was cleaned. 409 stayed.");
        assert_eq!(
            cleaned_then(&c),
            ["18 registry entries stay, as they had changed since the look."]
        );
        // Nothing for certain: neither "nothing" nor a number is true.
        let mut c = done(0, vec![]);
        c.unknown = held(2, 0, 0);
        let said = say(&c);
        assert!(
            said.starts_with("Nothing was cleaned for certain."),
            "{said}"
        );
        assert!(
            said.contains("What became of 2 files isn't known"),
            "{said}"
        );
        assert!(!said.contains("you can undo"), "{said}");
        let mut c = done(0, vec![]);
        c.half = 1;
        let said = say(&c);
        assert!(!said.contains("Nothing was cleaned."), "{said}");
        assert!(said.contains("1 registry key was left half done"), "{said}");
        // All four at once.
        let mut c = done(403, vec![(Why::InUse, 6)]);
        (c.skipped, c.half, c.unknown) = (3, 2, held(1, 0, 0));
        let said = say(&c);
        for part in [
            "Cleaned: 403 files, 2.1 GB, in 12.4 s. 9 stayed.",
            "Kept, so you can undo.",
            "What became of 1 file isn't known: an undo leaves it as it is.",
            "2 registry keys were left half done",
            "3 registry entries stay",
        ] {
            assert!(said.contains(part), "{part:?} not in {said}");
        }
    }

    #[test]
    fn files_of_databases_are_said_to_stay() {
        assert_eq!(databases((0, 0)), None);
        assert_eq!(
            databases((24, 90 << 20)).unwrap(),
            "24 files belong to databases and stay (90 MB): this version leaves databases whole."
        );
        let one = databases((1, 4096)).unwrap();
        assert!(one.starts_with("1 file belongs to a database and stays"));
    }

    #[test]
    fn what_does_not_fit_is_said() {
        assert_eq!(
            rest(50_000, 13_120),
            "50,000 of 63,120 files now, the rest in the next clean."
        );
        assert_eq!(
            full(50_000, true),
            "Nothing was cleaned: no more files fit. Earlier cleans take up 50,000 places. A clean \
             gives its places back once all of it is undone or deleted for good."
        );
        assert!(full(9, false).ends_with("once all of it is undone."));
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

    /// Registry entries are told of as files are: a clean or an undo of them only was never one
    /// of nothing.
    #[test]
    fn what_was_cut_off_counts_registry_entries() {
        let say = |what| {
            found(Found {
                what,
                unsure: 0,
                half: 0,
            })
        };
        let clean = |files, registry| Cutoff::Clean {
            clean: 5,
            files,
            registry,
        };
        let only = say(clean(0, 18));
        assert!(
            only.contains("18 registry entries had been cleaned"),
            "{only}"
        );
        assert!(!only.contains("before anything"), "{only}");
        assert!(say(clean(0, 0)).contains("before anything was cleaned"));
        assert!(say(clean(212, 18)).contains("212 files and 18 registry entries had been cleaned"));
        let undo = |back, of| Cutoff::Undo { clean: 4, back, of };
        assert!(
            say(undo(held(0, 0, 12), held(0, 0, 18)))
                .ends_with("12 of 18 registry entries are back.")
        );
        assert!(
            say(undo(held(30, 0, 2), held(88, 0, 18)))
                .ends_with("30 of 88 files and 2 of 18 registry entries are back.")
        );
        assert!(
            say(Cutoff::Deletion {
                clean: 3,
                gone: held(40, 0, 18),
                rest: Held::default(),
                stuck: Held::default(),
            })
            .ends_with("for this clean: 40 files and the backup of 18 registry entries.")
        );
    }

    /// Whoever chose "Delete them now" has to know that what went before the cut is still kept.
    #[test]
    fn a_clean_cut_off_says_that_it_is_kept() {
        let what = Cutoff::Clean {
            clean: 5,
            files: 212,
            registry: 0,
        };
        let said = found(Found {
            what,
            unsure: 0,
            half: 0,
        });
        assert!(said.contains("still kept and can be undone"), "{said}");
    }

    #[test]
    fn what_the_start_found_has_its_numbers() {
        let say = |what, unsure| {
            found(Found {
                what,
                unsure,
                half: 0,
            })
        };
        let deletion = |files, rest| Cutoff::Deletion {
            clean: 3,
            gone: held(files, 0, 0),
            rest: held(rest, 0, 0),
            stuck: Held::default(),
        };
        let clean = |files| Cutoff::Clean {
            clean: 5,
            files,
            registry: 0,
        };
        assert_eq!(
            say(clean(212), 0),
            "A clean was cut off (a crash, a power cut or a forced end). 212 files had been \
             cleaned, are still kept and can be undone."
        );
        assert!(!say(clean(0), 0).contains("undone"), "nothing to undo");
        assert!(
            say(clean(1), 1)
                .ends_with("1 file isn't as Mister Cleaner left it. It wasn't touched.")
        );
        let undo = Cutoff::Undo {
            clean: 4,
            back: held(30, 0, 0),
            of: held(88, 0, 0),
        };
        assert_eq!(
            say(undo, 3),
            "An undo was cut off (a crash, a power cut or a forced end). 30 of 88 files are back. 3 files \
             aren't as Mister Cleaner left them. They weren't touched."
        );
        assert_eq!(
            say(deletion(40, 0), 0),
            "A deletion was cut off (a crash, a power cut or a forced end). Mister Cleaner finished it for \
             this clean: 40 files."
        );
        // Only the part that was under way is finished at the start; the rest was never begun.
        assert_eq!(
            say(deletion(768, 4_232), 0),
            "A deletion was cut off (a crash, a power cut or a forced end). 768 files are gone for good. 4,232 files \
             are still kept: they can be undone or deleted in Past cleans."
        );
        assert!(say(Cutoff::Damage, 0).contains("deletes nothing"));
    }

    /// What the start couldn't finish deleting is neither finished nor can it be undone.
    #[test]
    fn a_deletion_the_start_could_not_finish_says_so() {
        let say = |gone, rest, stuck| {
            found(Found {
                what: Cutoff::Deletion {
                    clean: 2,
                    gone,
                    rest,
                    stuck,
                },
                unsure: 0,
                half: 0,
            })
        };
        let none = Held::default();
        let said = say(held(38, 0, 0), none, held(2, 0, 0));
        assert!(!said.contains("finished"), "{said}");
        assert!(
            said.contains("2 files couldn't be deleted yet, and can't be undone any more"),
            "{said}"
        );
        assert!(!said.contains("can be undone"), "{said}");
        let said = say(none, held(5, 0, 0), held(1, 0, 0));
        assert!(!said.contains("gone for good"), "{said}");
        assert!(said.contains("1 file couldn't be deleted yet"), "{said}");
        assert!(said.contains("5 files are still kept: they can be undone"));
    }

    /// Mister Cleaner itself left a registry key half done: that isn't "It wasn't touched".
    #[test]
    fn a_half_done_key_is_not_said_to_be_untouched() {
        let say = |unsure, half| {
            found(Found {
                what: Cutoff::Clean {
                    clean: 5,
                    files: 0,
                    registry: 17,
                },
                unsure,
                half,
            })
        };
        let said = say(0, 1);
        assert!(
            said.ends_with("1 registry key was left half done, and its backup is still kept."),
            "{said}"
        );
        assert!(!said.contains("touched"), "{said}");
        let said = say(3, 2);
        assert!(said.contains("2 registry keys were left half done"));
        assert!(said.ends_with("They weren't touched."), "{said}");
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

    fn broke(why: Failed, files: u64) -> End {
        End::Broke {
            why,
            rest: held(files, 0, 0),
        }
    }

    /// "Delete them now" that left something says neither that all is deleted nor what was freed, and
    /// promises no undo: what is left, and whether it can be undone, is in the list.
    #[test]
    fn a_deletion_that_left_something_promises_nothing() {
        let mut c = done(403, vec![]);
        c.how = How::DeleteNow;
        c.clean = Some(9);
        assert!(cleaned(&c).starts_with("Cleaned: 403 files"));
        let then = cleaned_then(&c).concat();
        assert!(then.contains("Not all of it could be deleted"), "{then}");
        assert!(!then.contains("freed") && !then.contains("undo"), "{then}");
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
        for end in [
            End::Stopped(held(796, 0, 0)),
            broke(Failed::NoRoom("C:".into()), 312),
        ] {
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
        c.end = End::Stopped(held(796, 0, 0));
        assert_eq!(
            cleaned(&c),
            "Stopped. 1,204 files were cleaned, 796 files weren't looked at any more."
        );
        c.end = End::Stopped(held(0, 0, 1));
        assert_eq!(
            cleaned(&c),
            "Stopped. 1,204 files were cleaned, 1 registry entry wasn't looked at any more."
        );
        // Files went: whatever stopped it, never "nothing was changed".
        c.end = broke(Failed::InUse, 0);
        assert!(!cleaned_then(&c).concat().contains("changed"));
        c.end = broke(Failed::NoRoom("C:".into()), 0);
        assert_eq!(cleaned(&c), "Stopped. 1,204 files were cleaned.");
        c.end = broke(Failed::NoRoom("C:".into()), 312);
        assert_eq!(
            cleaned(&c),
            "Stopped. 1,204 files were cleaned, 312 files weren't looked at any more."
        );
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

    /// Stopped, an undo and a deletion say what they did, and that the rest is as it was; a stop that
    /// came too late isn't told as one.
    #[test]
    fn what_a_stop_left_can_still_be_undone() {
        let mut b = PutBack {
            files: 127,
            rest: held(85, 0, 18),
            ..PutBack::default()
        };
        assert_eq!(
            put_back(&b),
            [
                "Stopped. 127 files are back.",
                "85 files and 18 registry entries weren't begun: they are still kept, and can be \
                 undone."
            ]
        );
        b.left = vec![(Kept::Newer, 3)];
        assert_eq!(
            put_back(&b)[2],
            "3 files: a newer file is in its place.",
            "the reasons stay"
        );
        b = PutBack {
            rest: held(1, 0, 0),
            ..PutBack::default()
        };
        assert_eq!(
            put_back(&b),
            [
                "Stopped. Nothing was put back.",
                "1 file wasn't begun: it is still kept, and can be undone."
            ]
        );
        b = PutBack {
            files: 212,
            ..PutBack::default()
        };
        assert_eq!(
            put_back(&b),
            ["Undone: 212 files are back where they were."]
        );
        let mut d = Deleted {
            files: 90,
            bytes: 41 << 20,
            rest: held(122, 0, 0),
            ..Deleted::default()
        };
        assert_eq!(
            deleted(&d),
            [
                "Stopped. Deleted: 90 files, about 41 MB freed.",
                "122 files weren't begun: they are still kept, and can be undone."
            ]
        );
        d.rest = held(0, 0, 0);
        assert!(!deleted(&d).concat().contains("Stopped"));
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
            Kept::Half,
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
            ..PutBack::default()
        };
        assert_eq!(
            put_back(&b),
            ["Undone: 403 files are back where they were."]
        );
        b = PutBack {
            files: 391,
            left: vec![(Kept::Newer, 11), (Kept::Later, 1)],
            ..PutBack::default()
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
            ..PutBack::default()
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
            delete_question(held(300, 0, 0), 2).0,
            "Delete 300 kept files of 2 cleans for good?"
        );
        assert_eq!(
            deleting_frees(held(1, 4096, 0)),
            "Deleting the kept file frees about 4.0 KB."
        );
    }

    /// Trying again is offered only where it can help: a full drive, too many files and a record that
    /// can't be written have words of their own, and a damaged record isn't tried for ever.
    #[test]
    fn only_what_may_pass_is_tried_again() {
        for f in [
            Failed::NoRoom("C:".into()),
            Failed::TooMany,
            Failed::Unwritten,
            Failed::InUse,
            Failed::Busy,
        ] {
            assert!(again(&f), "{f:?}");
        }
        for f in [
            Failed::Raised,
            Failed::Damaged,
            Failed::NewerRecord,
            Failed::Restart,
        ] {
            assert!(!again(&f), "{f:?}");
            assert!(!list_unread(&f).contains("try again"), "{f:?}");
        }
        let mut said: Vec<String> = every_failure().iter().map(failed).collect();
        let all = said.len();
        said.sort();
        said.dedup();
        assert_eq!(said.len(), all, "each has its own words");
    }

    fn every_failure() -> Vec<Failed> {
        vec![
            Failed::NoRoom("C:".into()),
            Failed::TooMany,
            Failed::Unwritten,
            Failed::Damaged,
            Failed::NewerRecord,
            Failed::Restart,
            Failed::Insecure("X".into()),
            Failed::InUse,
            Failed::Busy,
            Failed::OtherPage,
            Failed::Raised,
            Failed::Folder("Documents".into()),
            Failed::Inside,
        ]
    }

    /// Whatever stops an order before it starts says that nothing was changed; after that, and of a
    /// list, nothing does.
    #[test]
    fn only_an_order_that_never_started_changed_nothing() {
        for f in every_failure() {
            assert!(failed(&f).contains("Nothing was changed"), "{f:?}");
            let others = [unfinished(&f), files_unread(&f), vec![list_unread(&f)]];
            assert!(!others.concat().concat().contains("changed"), "{f:?}");
        }
    }

    #[test]
    fn every_reason_something_is_not_deleted_has_its_own_words() {
        let all = [
            NotDeleted::InUse,
            NotDeleted::Denied,
            NotDeleted::Unknown,
            NotDeleted::Unsettled,
        ];
        let mut said = deleted(&Deleted {
            left: all.map(|why| (why, 1)).into(),
            ..Deleted::default()
        });
        assert_eq!(said[0], "Nothing was deleted.");
        // What was begun on can't be undone: the engine refuses it. What nobody knows about isn't put
        // back either.
        for (why, line) in all.iter().zip(&said[1..]) {
            assert!(!line.contains("can be undone"), "{line}");
            let begun = line.contains("can't be undone any more");
            assert_eq!(begun, *why != NotDeleted::Unsettled, "{line}");
        }
        said.sort();
        said.dedup();
        assert_eq!(said.len(), all.len() + 2);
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
            state(PastState::PartlyUndone(held(12, 4096, 0))),
            "partly undone: 12 files are still kept"
        );
        assert!(PastState::Kept.held() && !PastState::Undone.held());
        assert_eq!(state(PastState::Kept), "can be undone");
        assert_eq!(
            delete_question(held(1, 0, 0), 1),
            (
                "Delete 1 kept file for good?".into(),
                "Delete 1 file".into()
            )
        );
        let d = Deleted {
            files: 401,
            bytes: 2_180 << 20,
            left: vec![(NotDeleted::InUse, 2)],
            ..Deleted::default()
        };
        assert_eq!(
            deleted(&d),
            [
                "Deleted: 401 files, about 2.1 GB freed.",
                "2 couldn't be deleted yet, and can't be undone any more: a program has it open.",
                "\"Delete for good now\" tries again what couldn't be deleted.",
            ]
        );
        assert_eq!(
            state(PastState::PartlyDeleted {
                kept: held(1, 4096, 0),
                stuck: held(2, 4096, 0)
            }),
            "partly deleted: 1 file is still kept, 2 files couldn't be deleted yet"
        );
        let only = |kept, stuck| PastState::PartlyDeleted { kept, stuck };
        let (none, two) = (Held::default(), held(2, 0, 0));
        assert!(only(two, none).held() && only(two, none).deletable());
        assert!(!only(none, two).held() && only(none, two).deletable());
        assert!(!only(none, none).deletable());
        assert_eq!(
            still_kept(held(1, 4096, 3)),
            "The kept file still takes about 4.0 KB. The backup of 3 registry entries is kept too."
        );
    }
}
