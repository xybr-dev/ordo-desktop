//! Today, as the lists see it. A test sets the clock.

use std::time::Duration;

use domain::civil::CivilDate;
use time::OffsetDateTime;

use crate::history::time::local_offset;

/// Where the lists take the local date and time from.
pub(crate) trait Clock {
    fn now(&self) -> OffsetDateTime;
}

/// The operating system's clock, in local time.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc().to_offset(local_offset())
    }
}

/// The civil date of `at`; `None` for a clock set outside the calendar's
/// years.
pub(super) fn today(at: OffsetDateTime) -> Option<CivilDate> {
    let date = at.date();
    let year = u16::try_from(date.year()).ok()?;
    CivilDate::new(year, date.month().into(), date.day()).ok()
}

/// Past midnight by this much, so that a timer that fires a little early does
/// not find the old date.
const AFTER_MIDNIGHT: Duration = Duration::from_secs(1);

/// How long until the date changes after `at`.
pub(super) fn until_midnight(at: OffsetDateTime) -> Duration {
    let time = at.time();
    let passed =
        u64::from(time.hour()) * 3600 + u64::from(time.minute()) * 60 + u64::from(time.second());
    Duration::from_secs((24 * 3600_u64).saturating_sub(passed)) + AFTER_MIDNIGHT
}
