//! A made-up Windows: what each question gives, what was asked, and restore points that can be
//! removed and made without a Windows.

use std::cell::RefCell;
use std::collections::BTreeMap;

use mcl_changes::{NoRestorePoint, RestorePoint, RestorePointResult, RunProgress, SysError};
use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::os::{Wmi, WmiError, WmiRow};

use crate::acts::{Maker, Remover};
use crate::read::{self, Pc, Points, Reg, Volume, Why};

/// Two made-up volumes.
pub const C: &str = r"\\?\Volume{11111111-aaaa-4bbb-8ccc-222222222222}\";
pub const D: &str = r"\\?\Volume{33333333-dddd-4eee-8fff-444444444444}\";
const GB: u64 = 1 << 30;

/// A row of WMI's `SystemRestore`.
pub fn point(number: i64, name: &str, time: &str, kind: i64) -> WmiRow {
    BTreeMap::from([
        ("SequenceNumber".into(), Wmi::Int(number)),
        ("Description".into(), Wmi::Text(name.into())),
        ("CreationTime".into(), Wmi::Text(time.into())),
        ("RestorePointType".into(), Wmi::Int(kind)),
    ])
}

/// A row of `Win32_ShadowStorage`, as WMI writes it: numbers as text, a volume as a reference with
/// each `\` doubled.
pub fn storage(volume: &str, on: &str, used: u64, most: u64) -> WmiRow {
    let reference = |v: &str| {
        let doubled = v.replace('\\', r"\\");
        Wmi::Text(format!("Win32_Volume.DeviceID=\"{doubled}\""))
    };
    BTreeMap::from([
        ("Volume".into(), reference(volume)),
        ("DiffVolume".into(), reference(on)),
        ("UsedSpace".into(), Wmi::Text(used.to_string())),
        ("MaxSpace".into(), Wmi::Text(most.to_string())),
    ])
}

/// A PC with two drives; C: is protected and has five points.
pub struct FakePc {
    pub elevated: Option<bool>,
    pub points: Result<Vec<WmiRow>, WmiError>,
    pub storage: Result<Vec<WmiRow>, WmiError>,
    pub volumes: Option<Vec<Volume>>,
    pub clients: Reg,
    pub session: Reg,
    pub policy: Reg,
    /// The WMI queries, in their order.
    pub asked: RefCell<Vec<String>>,
}

impl Default for FakePc {
    fn default() -> FakePc {
        let volume = |id: &str, place: &str, label: &str, gb: u64| Volume {
            id: id.into(),
            place: place.into(),
            label: label.into(),
            size: Some(gb * GB),
        };
        FakePc {
            elevated: Some(true),
            points: Ok(vec![
                point(38, "Example Driver 4.2", "20261203141207.123456-000", 10),
                point(41, "Example Office", "20261211080455.000000-000", 0),
                point(42, "Windows Update", "20261215021000.500000-000", 17),
                point(45, "Scheduled Checkpoint", "20261219230102.000000-000", 7),
                point(
                    46,
                    "Before the new printer",
                    "20261222173000.000000-000",
                    16,
                ),
            ]),
            storage: Ok(vec![storage(C, C, 6 * GB + GB / 2, 10 * GB)]),
            volumes: Some(vec![
                volume(C, "C:", "Windows", 237),
                volume(D, "D:", "Files", 931),
            ]),
            clients: Reg::Value(RegValue::Multi(vec![
                r"\\?\Volume{11111111-AAAA-4bbb-8ccc-222222222222}\:(C%3A)".into(),
            ])),
            session: Reg::Value(RegValue::Dword(1)),
            policy: Reg::Missing,
            asked: RefCell::default(),
        }
    }
}

impl FakePc {
    /// The same PC, for a program without administrator rights.
    pub fn without_rights() -> FakePc {
        FakePc {
            elevated: Some(false),
            points: Err(WmiError::Denied),
            storage: Err(WmiError::Failed(0x8004_1014_u32 as i32)),
            ..FakePc::default()
        }
    }

    /// The same PC with System Restore off.
    pub fn off() -> FakePc {
        FakePc {
            points: Ok(Vec::new()),
            storage: Ok(Vec::new()),
            clients: Reg::Missing,
            session: Reg::Value(RegValue::Dword(0)),
            ..FakePc::default()
        }
    }
}

impl Pc for FakePc {
    fn elevated(&self) -> Option<bool> {
        self.elevated
    }

    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        self.asked.borrow_mut().push(query.into());
        match (namespace, query) {
            (read::POINTS_IN, read::POINTS) => self.points.clone(),
            (read::ROOM_IN, read::ROOM) => self.storage.clone(),
            _ => panic!("not a question of ours: {namespace}: {query}"),
        }
    }

    fn reg(&self, key: &str, value: &str) -> Reg {
        match (key, value) {
            (read::CLIENTS, read::CLIENT) => self.clients.clone(),
            (read::SETTINGS, read::SESSION) => self.session.clone(),
            (read::POLICY, read::DISABLED) => self.policy.clone(),
            _ => panic!("not a value of ours: {key}: {value}"),
        }
    }

    fn volumes(&self) -> Option<Vec<Volume>> {
        self.volumes.clone()
    }
}

/// What happens to a [`FakeRestore`] between two looks at its list.
pub type Meanwhile = Box<dyn FnMut(&mut FakePc)>;

/// System Restore, played.
#[derive(Default)]
pub struct FakeRestore {
    pub pc: FakePc,
    /// Windows' status for a removal; it removes only with 0.
    pub status: u32,
    /// Whether a removal it calls done does nothing.
    pub only_says_so: bool,
    /// The numbers it was asked to remove.
    pub removed: Vec<u32>,
    /// Runs when a removal or a new point is asked for, after it.
    pub meanwhile: Option<Meanwhile>,
    /// Why it makes no point.
    pub makes_none: Option<NoRestorePoint>,
}

impl FakeRestore {
    fn look(&self) -> Result<Points, Why> {
        read::points(&self.pc)
    }

    fn then(&mut self) {
        if let Some(mut f) = self.meanwhile.take() {
            f(&mut self.pc);
        }
    }

    fn rows(&mut self) -> &mut Vec<WmiRow> {
        self.pc.points.as_mut().expect("a list")
    }
}

impl Remover for FakeRestore {
    fn points(&mut self) -> Result<Points, Why> {
        self.look()
    }

    fn remove(&mut self, number: u32) -> u32 {
        self.removed.push(number);
        if self.status == 0 && !self.only_says_so {
            let its = Wmi::Int(i64::from(number));
            self.rows()
                .retain(|r| r.get("SequenceNumber") != Some(&its));
        }
        self.then();
        self.status
    }
}

impl Maker for FakeRestore {
    fn points(&mut self) -> Result<Points, Why> {
        self.look()
    }

    fn make(&mut self, name: &str, progress: &RunProgress) -> RestorePointResult {
        if progress.is_cancelled() {
            return Err(NoRestorePoint::Cancelled(Default::default()));
        }
        if let Some(why) = self.makes_none.clone() {
            return Err(why);
        }
        let newest = self.look().ok().and_then(|p| p.newest().map(|p| p.number));
        let number = newest.unwrap_or(0) + 1;
        self.rows().push(point(
            i64::from(number),
            name,
            "20261224020000.000000-000",
            12,
        ));
        self.then();
        Ok(RestorePoint {
            sequence: u64::from(number),
        })
    }
}

/// An error of the change engine's, for [`FakeRestore::makes_none`].
pub fn failed(why: &str) -> NoRestorePoint {
    NoRestorePoint::Failed(SysError::new(mcl_changes::ErrorKind::Other, why))
}
