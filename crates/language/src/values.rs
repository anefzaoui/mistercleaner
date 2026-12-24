//! Values as the language in use writes them: numbers, percent, sizes, dates.

use std::time::SystemTime;

use craft_i18n::{DateStyle, DateTime, TimeZone};

use crate::{fill, ltr, mark_in, now, tc, tn};

/// A whole number: `1,234` in English, `1.234` in German.
pub fn integer(n: u64) -> String {
    now().i18n.format().integer(n)
}

/// `value` with `decimals` digits after the decimal mark: `1.5`, `1,5`.
pub fn decimal(value: f64, decimals: usize) -> String {
    now().i18n.format().number(value, decimals)
}

/// `ratio` (0 to 1) in percent, with `decimals` digits: `13%`.
pub fn percent(ratio: f64, decimals: usize) -> String {
    now().i18n.format().percent(ratio, decimals)
}

/// A size's units above bytes, each 1024 of the one before.
const UNITS: [&str; 4] = [
    // For translators: a size in kilobytes (1024 bytes)
    mark_in("unit", "{n} KB"),
    // For translators: a size in megabytes
    mark_in("unit", "{n} MB"),
    // For translators: a size in gigabytes
    mark_in("unit", "{n} GB"),
    // For translators: a size in terabytes
    mark_in("unit", "{n} TB"),
];

/// A size as people read it: `512 bytes`, `4.2 KB`, `35 MB`. One digit after the decimal mark
/// below 10, none from there on, and never rounded up: in English, what Custom Clean shows.
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        // For translators: a size below one kilobyte
        return tn(bytes, "{n} byte", "{n} bytes");
    }
    let mut unit = 0;
    let mut one = 1024u64;
    while unit + 1 < UNITS.len() && bytes / one >= 1024 {
        one *= 1024;
        unit += 1;
    }
    let whole = bytes / one;
    let number = if whole < 10 {
        let tenths = u128::from(bytes) * 10 / u128::from(one);
        decimal(tenths as f64 / 10.0, 1)
    } else {
        integer(whole)
    };
    fill(tc("unit", UNITS[unit]), &[("n", &ltr(&number))])
}

/// The day of `at`, on this PC's clock: `Dec 24, 2026`.
pub fn date(at: SystemTime) -> String {
    written(DateTime::from_system(at, TimeZone::Local), DateStyle::DATE)
}

/// The day and time of `at`, to the minute, on this PC's clock.
pub fn date_time(at: SystemTime) -> String {
    let at = DateTime::from_system(at, TimeZone::Local);
    written(at, DateStyle::DATE_TIME)
}

pub(crate) fn written(at: DateTime, style: DateStyle) -> String {
    now().i18n.dates().format(at, style)
}
