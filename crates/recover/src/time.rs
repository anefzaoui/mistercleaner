//! The dates file systems keep.

/// A moment, as a file system wrote it down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct When {
    /// Seconds since the start of 1970.
    pub secs: i64,
    /// Counted in universal time; else it is the clock's own time where the file was written (FAT32
    /// keeps no more than that).
    pub utc: bool,
}

/// From 1601, where Windows counts from, to 1970.
const FROM_1601: i64 = 11_644_473_600;
/// The start of the year 10000: no file is from then.
const END: i64 = 253_402_300_800;

impl When {
    /// A Windows file time: 100 ns steps since 1601. None for one that isn't set or can't be.
    pub fn filetime(t: u64) -> Option<When> {
        let secs = i64::try_from(t / 10_000_000).ok()? - FROM_1601;
        (t != 0 && secs < END).then_some(When { secs, utc: true })
    }

    /// FAT's date and time, two seconds exact, in the clock's own time.
    pub fn dos(date: u16, time: u16) -> Option<When> {
        let (y, m, d) = (1980 + (date >> 9), (date >> 5) & 15, date & 31);
        let (h, min, s) = (time >> 11, (time >> 5) & 63, (time & 31) * 2);
        if !(1..=12).contains(&m) || d == 0 || d > 31 || h > 23 || min > 59 || s > 59 {
            return None;
        }
        let day = days(i64::from(y), i64::from(m), i64::from(d));
        // The 31st of a month that has none.
        if civil(day) != (i64::from(y), i64::from(m), i64::from(d)) {
            return None;
        }
        let secs = day * 86_400 + i64::from(h) * 3600 + i64::from(min) * 60 + i64::from(s);
        Some(When { secs, utc: false })
    }

    /// exFAT's: FAT's, with how far the clock was from universal time, when it knew.
    pub fn exfat(stamp: u32, zone: u8) -> Option<When> {
        let local = When::dos((stamp >> 16) as u16, stamp as u16)?;
        if zone & 0x80 == 0 {
            return Some(local);
        }
        // Seven bits with a sign, in quarters of an hour.
        let quarters = i64::from(((zone << 1) as i8) >> 1);
        Some(When {
            secs: local.secs - quarters * 900,
            utc: true,
        })
    }

    /// `2026-12-24 02:34`, for a clock `ahead` seconds ahead of universal time.
    pub fn text(self, ahead: i64) -> String {
        let secs = if self.utc {
            self.secs + ahead
        } else {
            self.secs
        };
        let (y, m, d) = civil(secs.div_euclid(86_400));
        let s = secs.rem_euclid(86_400);
        format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", s / 3600, s / 60 % 60)
    }
}

/// The days from 1970 to a date of our calendar, counted in years that start in March.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The date `days` after 1970 began.
pub(crate) fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_the_calendars() {
        // 2000-02-29 12:34:56 UTC.
        let secs = 951_827_696;
        let t = (secs + FROM_1601) as u64 * 10_000_000;
        let when = When::filetime(t).unwrap();
        assert_eq!(when, When { secs, utc: true });
        assert_eq!(when.text(0), "2000-02-29 12:34");
        assert_eq!(when.text(-13 * 3600), "2000-02-28 23:34");
        assert_eq!(When::filetime(0), None);
        assert_eq!(When::filetime(u64::MAX), None);
        for day in (-200_000..200_000).step_by(37) {
            let (y, m, d) = civil(day);
            assert_eq!(days(y, m, d), day);
        }
    }

    #[test]
    fn fats_date_is_the_clocks_own() {
        let date = (2026 - 1980) << 9 | 12 << 5 | 24;
        let time = 2 << 11 | 34 << 5 | 5;
        let when = When::dos(date, time).unwrap();
        assert!(!when.utc);
        assert_eq!(when.text(3600), "2026-12-24 02:34");
        // February has no 31st, no month is 0, no hour 24.
        assert_eq!(When::dos(46 << 9 | 2 << 5 | 31, 0), None);
        assert_eq!(When::dos(46 << 9 | 3, 0), None);
        assert_eq!(When::dos(date, 24 << 11), None);
        // exFAT's, an hour ahead of universal time, and half an hour behind it.
        let stamp = u32::from(date) << 16 | u32::from(time);
        assert_eq!(
            When::exfat(stamp, 0x84).unwrap().text(0),
            "2026-12-24 01:34"
        );
        assert_eq!(
            When::exfat(stamp, 0xFE).unwrap().text(0),
            "2026-12-24 03:04"
        );
        assert!(!When::exfat(stamp, 0).unwrap().utc);
    }
}
