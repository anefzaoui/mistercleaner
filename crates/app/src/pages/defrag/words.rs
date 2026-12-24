//! What the page says, in one place.

use mcl_defrag::{Drive, Kind, No, Plan, Progress, State, Stay, Still, Stop};

use super::drives::{Done, Why};
use crate::pages::custom::{count_text, size_text};

/// Always on the page while its drives don't exist.
pub const MADE_UP: &str =
    "These drives are made up, to show how this page works. Mister Cleaner can't read yours yet.";

pub const NOT_YET: [&str; 3] = [
    "Analyze finds out where each file lies on this drive, which ones are in pieces, and what a \
     defragmentation would do.",
    "It only reads. Nothing on the drive is moved or changed.",
    "Only an administrator may look at a whole drive, so on your own drives Windows will ask for \
     your permission first.",
];

/// Why the button that would change something is off.
pub const DEFRAG_OFF: &str =
    "Defrag is off: this version shows what it would do, and moves nothing.";
pub const OPTIMIZE_OFF: &str = "Optimize is off: this version doesn't start it yet.";

pub fn ssd(drive: &Drive, seven: bool) -> [String; 3] {
    let last = if seven {
        "Windows 7 tells the drive which parts are free whenever a file is deleted. There is nothing \
         more to do."
    } else {
        "What can help is a retrim: Windows tells the drive once more which parts are free. Optimize \
         will ask Windows to do that now."
    };
    [
        format!("{} is an SSD, so Mister Cleaner doesn't defragment it.", drive.name),
        "An SSD has no moving parts: a file in many pieces reads about as fast as a whole one, and \
         each move wears the drive."
            .into(),
        last.into(),
    ]
}

pub fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::HardDisk => "Hard disk",
        Kind::Ssd => "SSD",
        Kind::Unknown => "Not known",
    }
}

pub fn no(no: No) -> &'static str {
    match no {
        No::Ssd => "This is an SSD, so there is no plan to defragment it.",
        No::KindNotKnown => {
            "No plan: Windows doesn't say whether this is a hard disk or an SSD, and an SSD is never \
             defragmented."
        }
        No::NotWritable => "No plan: this drive can only be read, or isn't one of this PC's own.",
        No::FileSystem => "No plan: Mister Cleaner plans only for NTFS, FAT and FAT32 drives.",
        No::MarkedForCheck => {
            "No plan: Windows has marked this drive for a check. Let Windows check it first (chkdsk)."
        }
        No::Encrypting => {
            "No plan: BitLocker is encrypting or decrypting this drive. Come back when it is done."
        }
        No::NotSure => {
            "No plan: Windows didn't say whether this drive needs a check or is being encrypted."
        }
    }
}

pub fn failed(why: Why) -> String {
    match why {
        Why::Late => "The drive didn't answer in time. Analyze tries again.".into(),
        Why::Stop(Stop::Windows(n)) => format!("Windows didn't let the drive be read (error {n})."),
        Why::Stop(Stop::Odd(_)) => {
            "Windows' answers don't fit together, so nothing is shown. The drive may have changed \
             meanwhile: Analyze tries again."
                .into()
        }
        Why::Stop(Stop::Cancelled) => STOPPED.into(),
        Why::Ours => {
            "The drive couldn't be read: something went wrong inside Mister Cleaner. Its log says more."
                .into()
        }
    }
}

pub const STOPPED: &str = "Stopped. The drive is as it was: Analyze only reads.";

pub fn progress(drive: &Drive, p: Progress) -> String {
    let share = mcl_defrag::Share {
        part: p.clusters,
        whole: p.of,
    };
    match p.of {
        0 => format!("Reading {} Finding the free space.", drive.name),
        _ => format!(
            "Reading {} {} so far, {} of the space in use.",
            drive.name,
            files(p.files),
            share.text()
        ),
    }
}

fn files(n: u64) -> String {
    match n {
        1 => "1 file".into(),
        n => format!("{} files", count_text(n)),
    }
}

pub fn state(state: State) -> &'static str {
    match state {
        State::Fragmented => "Fragmented",
        State::Still => "Can't be moved",
        State::Table => "File table",
        State::Whole => "Whole",
        State::Free => "Free",
    }
}

fn still(why: Still) -> &'static str {
    match why {
        Still::PageFile => "Stays: Windows' page file",
        Still::Hibernation => "Stays: Windows' sleep file",
        Still::FileTable | Still::FileSystem => "Stays: the file system's own",
        Still::RestorePoints => "Stays: restore points",
        Still::Boot => "Stays: starts Windows",
    }
}

/// What a defragmentation would do with a file.
pub fn fate(done: &Done, file: usize) -> &'static str {
    match (&done.plan, done.stays[file]) {
        (_, Some(Stay::Still(why))) => still(why),
        (Err(_), _) => match done.analysis.fragmented[file].still {
            Some(why) => still(why),
            None => "No plan for this drive",
        },
        (Ok(_), Some(Stay::NoRoom)) => "Stays: no free space is large enough",
        (Ok(_), None) => "Goes in one piece",
    }
}

/// The two lines on the plan. They count what the table under them lists: every file in pieces, the
/// ones that stay where they are too.
pub fn plan(done: &Done) -> [String; 2] {
    let f = &done.analysis.figures;
    let listed = &done.analysis.fragmented;
    let unread = match f.unread {
        0 => String::new(),
        n => format!(" Not read: {}.", files(n)),
    };
    let all = files(f.files + f.still);
    let found = match listed.len() as u64 {
        0 => format!("None of {all} is in pieces.{unread}"),
        n => format!(
            "{} of {all} {} in pieces, {} pieces in all.{unread}",
            count_text(n),
            if n == 1 { "is" } else { "are" },
            count_text(listed.iter().map(|f| f.fragments as u64).sum()),
        ),
    };
    let plan = match &done.plan {
        Err(why) => no(*why).to_owned(),
        Ok(_) if listed.is_empty() => "There is nothing to defragment.".into(),
        Ok(p) => {
            let mut s = if p.moves.is_empty() {
                "A defragmentation would move nothing.".to_owned()
            } else {
                format!(
                    "A defragmentation would put {} in one piece and move {}.",
                    files(p.moves.len() as u64),
                    size_text(p.clusters * done.analysis.cluster),
                )
            };
            let no_room = p.stay.iter().filter(|s| s.1 == Stay::NoRoom).count();
            if no_room > 0 {
                s += &format!(
                    " No free space is large enough for {}.",
                    files(no_room as u64)
                );
            }
            if p.stay.len() > no_room {
                let n = (p.stay.len() - no_room) as u64;
                s += &format!(
                    " {} {}: {}.",
                    files(n),
                    if n == 1 { "stays" } else { "stay" },
                    held(p)
                );
            }
            if p.low_space {
                s += " Under 15 % is free.";
            }
            s
        }
    };
    [found, plan]
}

/// What holds the files that stay, each reason once: "Windows' page file, restore points".
fn held(plan: &Plan) -> String {
    let mut all: Vec<&str> = Vec::new();
    for (_, why) in &plan.stay {
        if let Stay::Still(why) = why {
            let why = still(*why).trim_start_matches("Stays: ");
            if !all.contains(&why) {
                all.push(why);
            }
        }
    }
    all.join(", ")
}
