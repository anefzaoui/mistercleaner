//! The page's states with a made-up PC (`MCL_TOOLS_DEMO`, debug and `dev` builds, and every test):
//! the points and drives of the PC a picture is taken on are nobody else's business.

use mcl_restore::{Drive, Limit, Point, Points, Protection, Room, Volume, Why};

use super::Part;
use crate::tools::reading::Stands;

pub struct MadeUp {
    pub parts: Vec<Part>,
    pub stands: Stands,
}

const GB: u64 = 1 << 30;

/// The state `which`; any other word is the page with its points.
pub fn of(which: &str) -> MadeUp {
    let mut points = Ok(points());
    let mut drives = drives();
    let all_rooms = |drives: &mut Vec<Drive>, room: Room| {
        for d in drives {
            d.room = room.clone();
        }
    };
    match which {
        "none" => {
            points = Ok(Points::default());
            all_rooms(&mut drives, Room::Nothing);
        }
        "off" | "policy" | "server" => {
            points = match which {
                "server" => Err(Why::NotHere),
                _ => Ok(Points::default()),
            };
            for d in &mut drives {
                d.protection = match which {
                    "policy" => Protection::OffByPolicy,
                    _ => Protection::Off,
                };
            }
            all_rooms(&mut drives, Room::Nothing);
        }
        "rights" => {
            points = Err(Why::Rights);
            all_rooms(&mut drives, Room::NotRead(Why::Rights));
        }
        "failed" => {
            points = Err(Why::Failed(0x8004_1001_u32 as i32));
            all_rooms(&mut drives, Room::NotRead(Why::Failed(1)));
        }
        "many" => points = Ok(many()),
        "dates" => {
            points = points.map(|mut p| {
                p.all[1].made = None;
                p.all[3].description.clear();
                p.unread = 1;
                p
            });
            drives[0].protection = Protection::NotKnown;
        }
        "reading" => {
            return MadeUp {
                parts: Vec::new(),
                stands: Stands::Reading,
            };
        }
        "late" => {
            all_rooms(&mut drives, Room::Reading);
            return MadeUp {
                parts: vec![Part::Drives(Some(drives))],
                stands: Stands::Late,
            };
        }
        _ => {}
    }
    let made = match &points {
        Ok(p) => p.all.iter().map(time).collect(),
        Err(_) => Vec::new(),
    };
    MadeUp {
        parts: vec![
            Part::Drives(Some(drives.clone())),
            Part::Points(points, made),
            Part::Room(drives),
        ],
        stands: Stands::Done,
    }
}

/// The day before 1 December 2026, in days since 1970: every made-up point is of that month.
const BEFORE: i64 = 20_787;

/// A made-up point's time, the same on every PC: written without a time zone.
fn time(p: &Point) -> String {
    let Some(t) = p.made else {
        return String::new();
    };
    let (day, minute) = (t.div_euclid(86_400) - BEFORE, t.rem_euclid(86_400) / 60);
    format!("2026-12-{day:02} {:02}:{:02}", minute / 60, minute % 60)
}

/// The moment `day` December 2026, `hour`:`minute`.
fn at(day: i64, hour: i64, minute: i64) -> Option<i64> {
    Some((BEFORE + day) * 86_400 + hour * 3600 + minute * 60)
}

fn points() -> Points {
    let point = |number, description: &str, made, kind| Point {
        number,
        description: description.into(),
        made,
        kind: Some(kind),
    };
    Points {
        all: vec![
            point(46, "Before the new printer", at(22, 17, 30), 16),
            point(45, "Scheduled Checkpoint", at(19, 23, 1), 7),
            point(42, "Windows Update", at(15, 2, 10), 17),
            point(41, "Installed Example Office", at(11, 8, 4), 0),
            point(38, "Example Graphics Driver 4.2", at(3, 14, 12), 10),
        ],
        unread: 0,
    }
}

fn many() -> Points {
    Points {
        all: (1..=60)
            .rev()
            .map(|n| Point {
                number: n,
                description: format!("Scheduled Checkpoint {n}"),
                made: at(1 + i64::from(n) / 3, i64::from(n) % 24, 0),
                kind: Some(7),
            })
            .collect(),
        unread: 0,
    }
}

fn drives() -> Vec<Drive> {
    let drive = |n: u32, place: &str, label: &str, gb: u64, protection, room| Drive {
        volume: Volume {
            id: format!(r"\\?\Volume{{{n:08x}-aaaa-4bbb-8ccc-222222222222}}\"),
            place: place.into(),
            label: label.into(),
            size: Some(gb * GB),
        },
        protection,
        room,
    };
    let taken = Room::Taken {
        used: 6 * GB + GB / 2,
        limit: Limit::Bytes(12 * GB),
        on: None,
    };
    vec![
        drive(1, "C:", "Windows", 237, Protection::On, taken),
        drive(2, "D:", "Files", 931, Protection::Off, Room::Nothing),
    ]
}
