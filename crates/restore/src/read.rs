//! What is read, and what it means.

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::os::{Wmi, WmiError, WmiRow};
use mcl_sysinfo::os_more::wmi_time;

/// Where System Restore's own WMI class is, and what is asked of it.
pub const POINTS_IN: &str = r"ROOT\DEFAULT";
pub const POINTS: &str =
    "SELECT SequenceNumber, Description, CreationTime, RestorePointType FROM SystemRestore";

/// Where the room for shadow copies is told, and what is asked.
pub const ROOM_IN: &str = r"ROOT\CIMV2";
pub const ROOM: &str = "SELECT UsedSpace, MaxSpace, Volume, DiffVolume FROM Win32_ShadowStorage";

/// The key (of the computer, the 64-bit view) and the value that list the volumes System Restore
/// protects, one text each: `\\?\Volume{...}\:(C%3A)`.
pub const CLIENTS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients";
pub const CLIENT: &str = "{09F7EDC5-294E-4180-AF6A-FB0E6A0E9513}";

/// System Restore's own settings: `RPSessionInterval` is 0 while it is off on every drive.
pub const SETTINGS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore";
pub const SESSION: &str = "RPSessionInterval";

/// The policy that turns System Restore off (1).
pub const POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore";
pub const DISABLED: &str = "DisableSR";

/// `MaxSpace` when no limit is set (vss.h `VSS_ASSOC_NO_MAX_SPACE`, -1).
const NO_LIMIT: u64 = u64::MAX;

/// A registry value, and whether it is surely not there or couldn't be read.
#[derive(Clone, Debug, PartialEq)]
pub enum Reg {
    Value(RegValue),
    Missing,
    Unread,
}

/// A drive of this PC that could be protected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    /// Its name for Windows, `\\?\Volume{...}\`.
    pub id: String,
    /// Where it is, `C:` (or the folder it is mounted in).
    pub place: String,
    pub label: String,
    pub size: Option<u64>,
}

/// What is asked of Windows, for reading only.
pub trait Pc {
    /// Whether this program has administrator rights; none when Windows doesn't say.
    fn elevated(&self) -> Option<bool>;
    /// A WMI query's whole answer, or an error.
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError>;
    /// A value of the computer's registry, in the 64-bit view.
    fn reg(&self, key: &str, value: &str) -> Reg;
    /// The fixed drives; none when they couldn't be listed.
    fn volumes(&self) -> Option<Vec<Volume>>;
}

/// Why something couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It takes administrator rights.
    Rights,
    /// This Windows has no System Restore (Server editions).
    NotHere,
    /// Windows didn't answer in time.
    Late,
    /// Windows' error.
    Failed(i32),
}

impl Why {
    /// By `error`, for a program with (`elevated`) or without administrator rights.
    fn of(error: WmiError, elevated: Option<bool>) -> Why {
        match error {
            WmiError::Missing => Why::NotHere,
            WmiError::Denied => Why::Rights,
            WmiError::TimedOut => Why::Late,
            // Without rights Windows gives other errors too: the rights come first.
            WmiError::Failed(_) if elevated == Some(false) => Why::Rights,
            WmiError::Failed(code) => Why::Failed(code),
        }
    }

    /// As the page says it, after what couldn't be read.
    pub fn says(self) -> String {
        match self {
            Why::Rights => "takes administrator rights".into(),
            Why::NotHere => "this Windows has no System Restore".into(),
            Why::Late => "Windows didn't answer in time".into(),
            Why::Failed(code) => format!("Windows gave an error (0x{:08X})", code as u32),
        }
    }
}

/// A restore point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    /// Its number: Windows counts up.
    pub number: u32,
    /// What the program that made it called it; it may be empty.
    pub description: String,
    /// Seconds since 1970; none when Windows' date is none.
    pub made: Option<i64>,
    /// Windows' number for its kind.
    pub kind: Option<u32>,
}

impl Point {
    /// What it was made for, in words.
    pub fn kind(&self) -> String {
        let Some(kind) = self.kind else {
            return "Not known".into();
        };
        // The numbers are srrestoreptapi.h's.
        match kind {
            0 => "Program installed",
            1 => "Program removed",
            6 => "Windows restored",
            7 => "Made by Windows",
            10 => "Driver installed",
            11 => "First start",
            12 => "Settings changed",
            13 => "Change cancelled",
            14 | 15 => "Backup",
            16 => "Made by hand",
            17 => "Windows Update",
            18 => "Critical update",
            other => return format!("Other ({other})"),
        }
        .into()
    }
}

/// The restore points, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Points {
    pub all: Vec<Point>,
    /// How many Windows listed that had no number of their own to go by.
    pub unread: usize,
}

impl Points {
    /// By what WMI gave.
    fn of(rows: &[WmiRow]) -> Points {
        let mut points = Points::default();
        for row in rows {
            let number = row
                .get("SequenceNumber")
                .and_then(Wmi::int)
                .and_then(|n| u32::try_from(n).ok());
            let Some(number) = number else {
                points.unread += 1;
                continue;
            };
            if points.all.iter().any(|p| p.number == number) {
                // Two with one number: which one a removal would take isn't known.
                points.unread += 1;
                continue;
            }
            points.all.push(Point {
                number,
                description: row
                    .get("Description")
                    .and_then(Wmi::text)
                    .unwrap_or_default(),
                made: match row.get("CreationTime") {
                    Some(Wmi::Text(t)) => time(t),
                    _ => None,
                },
                kind: row
                    .get("RestorePointType")
                    .and_then(Wmi::int)
                    .and_then(|k| u32::try_from(k).ok()),
            });
        }
        points.all.sort_by_key(|p| std::cmp::Reverse(p.number));
        points
    }

    /// The newest, when the list is whole.
    pub fn newest(&self) -> Option<&Point> {
        self.all.first().filter(|_| self.unread == 0)
    }

    pub fn by_number(&self, number: u32) -> Option<&Point> {
        self.all.iter().find(|p| p.number == number)
    }
}

/// WMI's time in seconds since 1970; none for a day its month doesn't have, too.
fn time(text: &str) -> Option<i64> {
    let at = wmi_time(text)?;
    let n = |a: usize, b: usize| text.trim().get(a..b)?.parse::<u32>().ok();
    let (year, month, day) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (day <= days).then_some(at)
}

/// The restore points.
pub fn points(pc: &dyn Pc) -> Result<Points, Why> {
    let elevated = pc.elevated();
    let rows = pc
        .wmi(POINTS_IN, POINTS)
        .map_err(|e| Why::of(e, elevated))?;
    if rows.is_empty() && elevated != Some(true) {
        // Without the rights an empty answer is no proof that there are none.
        return Err(Why::Rights);
    }
    Ok(Points::of(&rows))
}

/// Whether a drive is protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    On,
    Off,
    /// A policy turns System Restore off on every drive.
    OffByPolicy,
    NotKnown,
}

/// The most room a drive's shadow copies may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Bytes(u64),
    None,
    NotKnown,
}

/// The room a drive's shadow copies take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Room {
    /// Not told yet.
    Reading,
    /// None is set aside.
    Nothing,
    Taken {
        used: u64,
        limit: Limit,
        /// The volume they are kept on, when it is another one (its id).
        on: Option<String>,
    },
    NotRead(Why),
}

/// A drive, its protection and its room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub volume: Volume,
    pub protection: Protection,
    pub room: Room,
}

impl Drive {
    /// The share of its limit that is used, 0 to 1; without a limit, of the drive. None when that
    /// isn't known.
    pub fn share(&self) -> Option<f32> {
        let Room::Taken { used, limit, on } = &self.room else {
            return None;
        };
        let most = match limit {
            Limit::Bytes(n) => *n,
            Limit::None if on.is_none() => self.volume.size?,
            Limit::None | Limit::NotKnown => return None,
        };
        (most > 0).then(|| (*used as f64 / most as f64).clamp(0.0, 1.0) as f32)
    }
}

/// The part of a volume's name that is its own, `{...}` in lower case: the texts around it differ from
/// place to place.
fn guid(text: &str) -> Option<String> {
    let text = text.to_ascii_lowercase();
    let from = text.find("volume{")? + "volume".len();
    let whole = text.get(from..from + 38)?;
    let inside = whole.strip_prefix('{')?.strip_suffix('}')?;
    inside
        .bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b'-')
        .then(|| whole.to_string())
}

/// The drives, and whether each is protected; their room comes later ([`room`]). None when the drives
/// couldn't be listed.
pub fn drives(pc: &dyn Pc) -> Option<Vec<Drive>> {
    let volumes = pc.volumes()?;
    let all = protected(pc);
    let one = |volume: Volume| {
        let protection = match &all {
            Protected::ByPolicy => Protection::OffByPolicy,
            Protected::NotKnown => Protection::NotKnown,
            Protected::These(list) => match guid(&volume.id) {
                Some(id) if list.contains(&id) => Protection::On,
                Some(_) => Protection::Off,
                None => Protection::NotKnown,
            },
        };
        Drive {
            volume,
            protection,
            room: Room::Reading,
        }
    };
    Some(volumes.into_iter().map(one).collect())
}

enum Protected {
    ByPolicy,
    NotKnown,
    These(Vec<String>),
}

fn protected(pc: &dyn Pc) -> Protected {
    match pc.reg(POLICY, DISABLED) {
        Reg::Value(RegValue::Dword(1)) => return Protected::ByPolicy,
        Reg::Value(_) | Reg::Missing => {}
        Reg::Unread => return Protected::NotKnown,
    }
    let off_everywhere = pc.reg(SETTINGS, SESSION) == Reg::Value(RegValue::Dword(0));
    match pc.reg(CLIENTS, CLIENT) {
        Reg::Missing => Protected::These(Vec::new()),
        Reg::Value(RegValue::Multi(list)) => {
            let ids: Vec<String> = list.iter().filter_map(|t| guid(t)).collect();
            // A text that names no volume, or a list of drives while System Restore says it is
            // off: which is true isn't known.
            if ids.len() < list.iter().filter(|t| !t.is_empty()).count()
                || (off_everywhere && !ids.is_empty())
            {
                return Protected::NotKnown;
            }
            Protected::These(ids)
        }
        Reg::Value(_) | Reg::Unread => Protected::NotKnown,
    }
}

/// Fills in each drive's room.
pub fn room(pc: &dyn Pc, drives: &mut [Drive]) {
    let elevated = pc.elevated();
    // Without the rights Windows starts its shadow copy service only to refuse.
    let rows = match elevated {
        Some(false) => Err(Why::Rights),
        _ => pc.wmi(ROOM_IN, ROOM).map_err(|e| Why::of(e, elevated)),
    };
    for drive in drives {
        drive.room = match &rows {
            Err(why) => Room::NotRead(*why),
            Ok(rows) => taken(rows, &drive.volume.id),
        };
    }
}

fn taken(rows: &[WmiRow], volume: &str) -> Room {
    let Some(id) = guid(volume) else {
        return Room::NotRead(Why::Failed(CUT));
    };
    let named = |row: &WmiRow, what: &str| match row.get(what) {
        Some(Wmi::Text(t)) => guid(t),
        _ => None,
    };
    let Some(row) = rows
        .iter()
        .find(|r| named(r, "Volume").as_ref() == Some(&id))
    else {
        return Room::Nothing;
    };
    // WMI gives 64-bit numbers as text, and one that is above i64 for "no limit".
    let number = |what: &str| match row.get(what)? {
        // -1, or the highest number the reader can hold in its place.
        Wmi::Int(-1 | i64::MAX) => Some(NO_LIMIT),
        Wmi::Int(n) => u64::try_from(*n).ok(),
        Wmi::Text(t) => t.trim().parse().ok(),
        _ => None,
    };
    let Some(used) = number("UsedSpace") else {
        return Room::NotRead(Why::Failed(CUT));
    };
    Room::Taken {
        used,
        limit: match number("MaxSpace") {
            Some(NO_LIMIT) => Limit::None,
            Some(n) => Limit::Bytes(n),
            None => Limit::NotKnown,
        },
        on: named(row, "DiffVolume").filter(|other| *other != id),
    }
}

/// `WBEM_E_FAILED`: an answer without what was asked for.
const CUT: i32 = 0x8004_1001_u32 as i32;

/// Where the volume with the id `on` ([`Room::Taken`]) is, among `drives`.
pub fn place_of<'a>(drives: &'a [Drive], on: &str) -> Option<&'a str> {
    drives
        .iter()
        .find(|d| guid(&d.volume.id).as_deref() == Some(on))
        .map(|d| d.volume.place.as_str())
}
