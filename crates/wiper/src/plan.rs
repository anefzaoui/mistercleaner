//! What a wipe would do, worked out before anything is asked or done.

use crate::drives::{Drive, NotNow};

/// What is wiped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum What {
    #[default]
    FreeSpace,
    /// Everything on the drive. Not written yet: [`plan`] refuses it for every drive.
    WholeDrive,
}

impl What {
    pub const ALL: [What; 2] = [What::FreeSpace, What::WholeDrive];

    pub fn label(self) -> &'static str {
        match self {
            What::FreeSpace => "Free space only",
            What::WholeDrive => "Whole drive",
        }
    }
}

/// How often it is written over. Once is enough for a hard disk of today; more is for those who
/// have to follow a rule that asks for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Times {
    #[default]
    One,
    Three,
    Seven,
}

impl Times {
    pub const ALL: [Times; 3] = [Times::One, Times::Three, Times::Seven];

    pub fn count(self) -> u32 {
        match self {
            Times::One => 1,
            Times::Three => 3,
            Times::Seven => 7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Times::One => "1 time",
            Times::Three => "3 times",
            Times::Seven => "7 times",
        }
    }
}

/// One drive of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub drive: Drive,
    /// How often this one is written over ([`crate::drives::Kind::once`]).
    pub times: u32,
    /// Why that is once, when more was asked for.
    pub once: Option<&'static str>,
    /// The bytes that stay free, and aren't written over.
    pub reserve: u64,
    /// The bytes that are.
    pub fill: u64,
}

impl Part {
    /// All it writes.
    pub fn writes(&self) -> u64 {
        self.fill.saturating_mul(self.times.into())
    }
}

/// What a wipe would do: one drive after the other, in this order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub parts: Vec<Part>,
    /// The ticked drives nothing can be done on, and why.
    pub left_out: Vec<(Drive, NotNow)>,
}

impl Plan {
    pub fn writes(&self) -> u64 {
        self.parts
            .iter()
            .fold(0, |all, p| all.saturating_add(p.writes()))
    }
}

/// Why there is no plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlan {
    /// Wiping a whole drive isn't there yet.
    NotBuilt,
    NothingTicked,
    /// None of the ticked drives can be wiped now.
    NothingLeft,
}

impl NoPlan {
    pub fn text(self) -> &'static str {
        match self {
            NoPlan::NotBuilt => "Wiping a whole drive isn't there yet.",
            NoPlan::NothingTicked => "Tick a drive first.",
            NoPlan::NothingLeft => "None of the ticked drives can be wiped now.",
        }
    }
}

/// The plan for the `ticked` drives.
pub fn plan(what: What, times: Times, ticked: &[&Drive]) -> Result<Plan, NoPlan> {
    if what == What::WholeDrive {
        return Err(NoPlan::NotBuilt);
    }
    if ticked.is_empty() {
        return Err(NoPlan::NothingTicked);
    }
    let mut plan = Plan::default();
    for drive in ticked {
        let once = drive.kind.once().filter(|_| times != Times::One);
        match drive.free_space() {
            Ok(fill) => plan.parts.push(Part {
                drive: (*drive).clone(),
                times: if once.is_some() { 1 } else { times.count() },
                once,
                reserve: drive.reserve(),
                fill,
            }),
            Err(why) => plan.left_out.push(((*drive).clone(), why)),
        }
    }
    if plan.parts.is_empty() {
        return Err(NoPlan::NothingLeft);
    }
    Ok(plan)
}

/// What wiping free space can't do, in the words of the page and of its question.
pub const LIMITS: [&str; 7] = [
    "SSDs, USB sticks and cards decide themselves where data goes and keep parts no program \
     reaches: old data may stay there. More times just wear them, so only a drive known to be a \
     hard disk is written over more than once.",
    "Restore points and earlier versions of files keep copies of what you deleted. The drive gets \
     nearly full during a wipe, and Windows may then delete some or all of them.",
    "The room that stays free for Windows isn't written over: old data may stay there.",
    "Cloud folders: what is online stays online, with its recycle bin and older versions.",
    "On a compressed drive, a second time may be written to other places than the first.",
    "The names of deleted files, very small files that are kept in the drive's file table, and \
     the unused ends of files that are still there stay.",
    "Files in the Recycle Bin aren't deleted yet: empty it first.",
];
