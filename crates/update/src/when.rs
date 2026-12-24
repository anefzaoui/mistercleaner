//! When to look for a new version without being asked: as the app starts, then once a day while it
//! stays open, unless the person switched it off (Options > Updates).

use std::time::{Duration, Instant};

/// The time between two looks while the app stays open.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether to look `now`: `on`, the person's switch; `last`, when this run last looked, asked or
/// not. Else how long until it is time, when it ever is.
pub fn due(on: bool, last: Option<Instant>, now: Instant) -> Result<(), Option<Duration>> {
    if !on {
        return Err(None);
    }
    match last.map(|last| EVERY.saturating_sub(now.saturating_duration_since(last))) {
        None | Some(Duration::ZERO) => Ok(()),
        Some(left) => Err(Some(left)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_at_start_then_once_a_day_and_never_when_switched_off() {
        let start = Instant::now();
        assert_eq!(due(true, None, start), Ok(()));
        assert_eq!(due(false, None, start), Err(None));
        let hour = Duration::from_secs(3600);
        assert_eq!(due(true, Some(start), start), Err(Some(EVERY)));
        assert_eq!(
            due(true, Some(start), start + hour),
            Err(Some(EVERY - hour))
        );
        assert_eq!(due(true, Some(start), start + EVERY), Ok(()));
        assert_eq!(due(true, Some(start), start + EVERY * 3), Ok(()));
        assert_eq!(due(false, Some(start), start + EVERY), Err(None));
        // A clock that went back.
        assert_eq!(due(true, Some(start + hour), start), Err(Some(EVERY)));
    }
}
