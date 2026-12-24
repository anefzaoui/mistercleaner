//! What Custom Clean says about earlier cleans, in words: counts, days and states.

use super::{
    CutFile, Day, Deleted, Failed, Fate, Held, Kept, Moment, NotDeleted, Past, PastState, Progress,
    PutBack,
};
use crate::pages::custom::{count_text, size_text};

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
        kinds.push(counted(h.folders, "empty folder", "empty folders"));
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
        // Of an emptied folder nothing is kept: an undo makes it.
        0 if h.registry == 0 => {
            let (it, takes) = if h.folders == 1 {
                ("it", "It takes")
            } else {
                ("them", "They take")
            };
            let folders = empty_folders(h.folders);
            return format!("{folders} went: an undo makes {it} again. {takes} no space.");
        }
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
    let mut out = vec![if all + all_entries + b.folders == 0 {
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

/// What a deletion for good did: a line, then one for each reason something is still there, with
/// whether it can be undone.
pub fn deleted(d: &Deleted) -> Vec<String> {
    let mut out = vec![deleted_first(d)];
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
    let what = match (d.files, d.registry) {
        (0, 0) => return "Nothing was deleted.".into(),
        (0, r) => return format!("Deleted: {}.", backup(r)),
        (n, 0) => files(n),
        (n, r) => format!("{} and {}", files(n), backup(r)),
    };
    format!("Deleted: {what}, about {} freed.", size_text(d.bytes))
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Where only they are left, no backup is said to be kept.
        assert_eq!(
            still_kept(some(0, 2, 0)),
            "2 empty folders went: an undo makes them again. They take no space."
        );
        assert_eq!(
            still_kept(some(0, 1, 0)),
            "1 empty folder went: an undo makes it again. It takes no space."
        );
        assert_eq!(
            still_kept(some(0, 2, 1)),
            "The backup of 1 registry entry is kept."
        );
        let folders = PastState::PartlyUndone(some(0, 2, 0));
        assert!(folders.held() && !folders.deletable(), "nothing to delete");
    }

    /// Several cleans have one bar: what the engine tells of the second goes on from the first.
    #[test]
    fn several_cleans_have_one_count() {
        let p = |done, of| Progress { done, of };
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
            ..PutBack::default()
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
