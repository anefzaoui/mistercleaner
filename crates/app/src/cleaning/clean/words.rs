//! What Custom Clean says about earlier cleans, in words: counts, days and states.

use super::{
    CutFile, Day, Deleted, Failed, Fate, Held, Kept, Moment, NotDeleted, Past, PastState, PutBack,
    Whose,
};
use crate::list::Command;
use crate::pages::custom::{count_text, size_text};

/// What the panel calls the earlier cleans, or the Registry section's earlier fixes.
impl Whose {
    fn pick<T>(self, cleans: T, fixes: T) -> T {
        match self {
            Whose::Cleans => cleans,
            Whose::Fixes => fixes,
        }
    }

    pub fn title(self) -> &'static str {
        self.pick("Past cleans", "Past fixes")
    }

    pub fn none_yet(self) -> &'static str {
        self.pick("No cleans yet.", "No fixes yet.")
    }

    pub fn reading(self) -> &'static str {
        self.pick(
            "Reading the list of cleans...",
            "Reading the list of fixes...",
        )
    }

    /// With nothing selected; `deletes`: deleting for good is offered too.
    pub fn select(self, deletes: bool) -> &'static str {
        if deletes {
            self.pick(
                "Select a clean to undo it or to delete its files for good.",
                "Select a fix to undo it or to delete its backup for good.",
            )
        } else {
            self.pick("Select a clean to undo it.", "Select a fix to undo it.")
        }
    }

    pub fn nothing(self, deletes: bool) -> &'static str {
        if deletes {
            self.pick(
                "No clean has anything that can be put back or deleted.",
                "No fix has anything that can be put back or deleted.",
            )
        } else {
            self.pick(
                "No clean has anything that can be put back.",
                "No fix has anything that can be put back.",
            )
        }
    }

    /// The list, when it couldn't be read.
    pub fn list_unread(self, f: &Failed) -> String {
        match self {
            Whose::Cleans => list_unread(f),
            Whose::Fixes => format!(
                "The list of fixes couldn't be read. {} Press Past fixes to try again.",
                why(f)
            ),
        }
    }

    /// The files or entries of one, when they couldn't be read.
    pub fn files_unread(self, f: &Failed) -> Vec<String> {
        match self {
            Whose::Cleans => files_unread(f),
            Whose::Fixes => vec!["The entries of this fix couldn't be read.".into(), why(f)],
        }
    }

    pub fn putting_back(self) -> &'static str {
        self.pick("Putting files back...", "Putting entries back...")
    }

    /// So many of what it holds.
    pub fn amount(self, n: u64) -> String {
        self.pick(files as fn(u64) -> String, entries)(n)
    }

    pub fn files(self) -> &'static str {
        self.pick("Files", "Entries")
    }

    pub fn reading_files(self) -> &'static str {
        self.pick(
            "Reading the list of files...",
            "Reading the list of entries...",
        )
    }

    pub fn no_files(self) -> &'static str {
        self.pick("No files.", "No entries.")
    }

    /// The menu's command that shows them.
    pub fn show(self) -> Command {
        self.pick(Command::ShowFiles, Command::ShowEntries)
    }

    /// What an undo did.
    pub fn put_back(self, b: &PutBack) -> Vec<String> {
        let mut said = put_back(b);
        if !b.notes.is_empty() {
            said.truncate(1);
            said.extend(b.notes.iter().cloned());
        }
        if self == Whose::Fixes && b.registry > 0 {
            said.push("Scan for issues again for a list that is up to date.".into());
        }
        said
    }

    /// How many fixes a deletion is about isn't said: they have no size to tell.
    pub fn delete_question(self, h: Held, n: usize) -> (String, String) {
        delete_question(h, self.pick(n, 1))
    }
}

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
    match (n, registry) {
        (n, 0) => files(n),
        (0, r) => entries(r),
        (n, r) => format!("{} and {}", files(n), entries(r)),
    }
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

/// What can still be done with an earlier clean.
pub fn state(s: PastState) -> String {
    match s {
        PastState::Kept => "can be undone".into(),
        PastState::PartlyUndone(h) | PastState::PartlyDeleted(h) => {
            let how = match s {
                PastState::PartlyDeleted(_) => "deleted",
                _ => "undone",
            };
            let are = if h.files + h.registry == 1 {
                "is"
            } else {
                "are"
            };
            format!(
                "partly {how}: {} {are} still kept",
                amount(h.files, h.registry)
            )
        }
        PastState::Undone => "undone".into(),
        PastState::Deleted => "deleted, can't be undone".into(),
    }
}

/// So many of one kind that an undo was about: those that are back, that stay, and whose kept copy
/// is gone.
fn undone(back: u64, left: &[(Kept, u64)]) -> (u64, u64, u64) {
    let count = |gone: bool| -> u64 {
        let of = |(why, n): &(Kept, u64)| (gone == (*why == Kept::Missing)).then_some(*n);
        left.iter().filter_map(of).sum()
    };
    let (stay, gone) = (count(false), count(true));
    (back + stay + gone, stay, gone)
}

/// What an undo did: a line, then one for each reason a file or a registry entry stays kept, and one
/// for those whose kept copy is gone, as they don't stay.
pub fn put_back(b: &PutBack) -> Vec<String> {
    let (all, stay, gone) = undone(b.files, &b.left);
    let (all_entries, stay_entries, gone_entries) = undone(b.registry, &b.left_registry);
    let mut out = vec![if all + all_entries == 0 {
        "There was nothing to put back.".into()
    } else if stay + gone + stay_entries + gone_entries == 0 {
        let (are, they) = if all + all_entries == 1 {
            ("is", "it was")
        } else {
            ("are", "they were")
        };
        format!(
            "Undone: {} {are} back where {they}.",
            amount(all, all_entries)
        )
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
    // Those that are gone come last.
    let of = |left: &[(Kept, u64)], registry| -> Vec<(Kept, u64, bool)> {
        let some = left.iter().filter(|(_, n)| *n > 0);
        some.map(|(why, n)| (*why, *n, registry)).collect()
    };
    let mut left = of(&b.left, false);
    left.extend(of(&b.left_registry, true));
    left.sort_by_key(|(why, ..)| *why == Kept::Missing);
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
            Kept::Unknown => "not known until Mister Cleaner is started again",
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

/// What a deletion for good did: a line, then one for each reason something is still kept.
pub fn deleted(d: &Deleted) -> Vec<String> {
    let mut out = vec![deleted_first(d)];
    out.extend(d.left.iter().filter(|(_, n)| *n > 0).map(|(why, n)| {
        let why = match why {
            NotDeleted::InUse => "a program has it open",
            NotDeleted::Denied => "Windows doesn't allow it",
            NotDeleted::Unknown => "Windows couldn't say that it is gone for good; try again",
            NotDeleted::Unsettled => {
                "what became of it in a crash isn't known, so it isn't deleted"
            }
        };
        format!("{}: {why}.", count_text(*n))
    }));
    out
}

fn deleted_first(d: &Deleted) -> String {
    let failed = match d.left.iter().map(|(_, n)| n).sum() {
        0 => String::new(),
        1 => " 1 is still kept, and can be undone:".into(),
        n => format!(" {} are still kept, and can be undone:", count_text(n)),
    };
    let what = match (d.files, d.registry) {
        (0, 0) => return format!("Nothing was deleted.{failed}"),
        (0, r) => return format!("Deleted: {}.{failed}", backup(r)),
        (n, 0) => files(n),
        (n, r) => format!("{} and {}", files(n), backup(r)),
    };
    format!(
        "Deleted: {what}, about {} freed.{failed}",
        size_text(d.bytes)
    )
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

/// What is still kept of `past`: what an undo puts back and a deletion takes.
pub fn held(p: &Past) -> Held {
    match p.state {
        PastState::PartlyUndone(h) | PastState::PartlyDeleted(h) => h,
        PastState::Kept => Held {
            files: p.files,
            bytes: p.bytes,
            registry: p.registry,
        },
        PastState::Undone | PastState::Deleted => Held::default(),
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

    fn held(files: u64, bytes: u64, registry: u64) -> Held {
        Held {
            files,
            bytes,
            registry,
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
                left: vec![],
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
        assert_eq!(
            said[0],
            "Nothing was deleted. 4 are still kept, and can be undone:"
        );
        said.sort();
        said.dedup();
        assert_eq!(said.len(), all.len() + 1);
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
            registry: 0,
            left: vec![(NotDeleted::InUse, 2)],
        };
        assert_eq!(
            deleted(&d),
            [
                "Deleted: 401 files, about 2.1 GB freed. 2 are still kept, and can be undone:",
                "2: a program has it open.",
            ]
        );
        assert_eq!(
            state(PastState::PartlyDeleted(held(2, 4096, 0))),
            "partly deleted: 2 files are still kept"
        );
        assert!(PastState::PartlyDeleted(held(2, 0, 0)).held());
        assert_eq!(
            still_kept(held(1, 4096, 3)),
            "The kept file still takes about 4.0 KB. The backup of 3 registry entries is kept too."
        );
    }
}
