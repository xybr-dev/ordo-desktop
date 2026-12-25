//! Local calendar dates and times of day, with no time zone.
//!
//! A Celebration's day and a Mass plan's schedule are wall-clock values in the
//! Parish's own place, so they are never converted.

use std::fmt;

use crate::identity::{days_from_civil, days_in_month};

/// The last year the four-digit text form can spell.
const LAST_YEAR: u16 = 9999;

/// One day of the proleptic Gregorian calendar, in years 0000 through 9999.
///
/// The text form is `YYYY-MM-DD`. Fields are ordered so that the derived order
/// is calendar order.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CivilDate {
    year: u16,
    month: u8,
    day: u8,
}

impl CivilDate {
    /// A day the calendar contains.
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, CivilError> {
        let last = days_in_month(u32::from(year), u32::from(month));
        if year > LAST_YEAR || day == 0 || u32::from(day) > last {
            return Err(CivilError::InvalidDate);
        }
        Ok(Self { year, month, day })
    }

    /// Parses `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Result<Self, CivilError> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
            return Err(CivilError::Malformed);
        }
        let year = number(bytes.get(..4))?;
        let month = number(bytes.get(5..7))?;
        let day = number(bytes.get(8..))?;
        let narrow = |value: u16| u8::try_from(value).map_err(|_| CivilError::InvalidDate);
        Self::new(year, narrow(month)?, narrow(day)?)
    }

    /// The year.
    pub fn year(self) -> u16 {
        self.year
    }

    /// The month, from 1.
    pub fn month(self) -> u8 {
        self.month
    }

    /// The day of the month, from 1.
    pub fn day(self) -> u8 {
        self.day
    }

    /// The preceding day; `None` before the first day of year 0000.
    pub fn previous(self) -> Option<Self> {
        let Self { year, month, day } = self;
        if day > 1 {
            return Self::new(year, month, day - 1).ok();
        }
        let (year, month) = match month {
            1 => (year.checked_sub(1)?, 12),
            _ => (year, month - 1),
        };
        let last = u8::try_from(days_in_month(u32::from(year), u32::from(month))).ok()?;
        Self::new(year, month, last).ok()
    }

    /// Whether the day is a Sunday.
    pub fn is_sunday(self) -> bool {
        let days = days_from_civil(
            i64::from(self.year),
            u32::from(self.month),
            u32::from(self.day),
        );
        // Day 0, 1970-01-01, was a Thursday.
        (days + 4).rem_euclid(7) == 0
    }
}

impl fmt::Display for CivilDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl fmt::Debug for CivilDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// A time of day to the minute, on the 24-hour clock.
///
/// The text form is `HH:MM`.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CivilTime {
    hour: u8,
    minute: u8,
}

impl CivilTime {
    /// A time from 00:00 through 23:59.
    pub fn new(hour: u8, minute: u8) -> Result<Self, CivilError> {
        if hour > 23 || minute > 59 {
            return Err(CivilError::InvalidTime);
        }
        Ok(Self { hour, minute })
    }

    /// Parses `HH:MM`.
    pub fn parse(text: &str) -> Result<Self, CivilError> {
        let bytes = text.as_bytes();
        if bytes.len() != 5 || bytes.get(2) != Some(&b':') {
            return Err(CivilError::Malformed);
        }
        let narrow = |value: u16| u8::try_from(value).map_err(|_| CivilError::InvalidTime);
        let hour = narrow(number(bytes.get(..2))?)?;
        let minute = narrow(number(bytes.get(3..))?)?;
        Self::new(hour, minute)
    }

    /// Reads a time as an operator types it: `6`, `6:00 PM`, `6pm`, `18.30`
    /// or `1830`. Without AM or PM the hour is on the 24-hour clock.
    pub fn from_typed(text: &str) -> Result<Self, CivilError> {
        const HALVES: [(&str, bool); 6] = [
            ("a.m.", false),
            ("p.m.", true),
            ("am", false),
            ("pm", true),
            ("a", false),
            ("p", true),
        ];
        let typed: String = text.split_whitespace().collect();
        let typed = typed.to_ascii_lowercase();
        let half = HALVES
            .iter()
            .find_map(|(end, pm)| Some((typed.strip_suffix(end)?, *pm)));
        let clock = half.map_or(typed.as_str(), |(clock, _)| clock);
        let (hour, minute) = match clock.split_once([':', '.']) {
            Some((hour, minute)) if minute.len() == 2 => (hour, minute),
            Some(_) => return Err(CivilError::Malformed),
            None => {
                let cut = match clock.len() {
                    3 | 4 => clock.len() - 2,
                    length => length,
                };
                let parts = clock.get(..cut).zip(clock.get(cut..));
                parts.ok_or(CivilError::Malformed)?
            }
        };
        if !(1..=2).contains(&hour.len()) {
            return Err(CivilError::Malformed);
        }
        let narrow = |value: u16| u8::try_from(value).map_err(|_| CivilError::InvalidTime);
        let mut hour = narrow(number(Some(hour.as_bytes()))?)?;
        let minute = narrow(number(Some(minute.as_bytes()))?)?;
        if let Some((_, pm)) = half {
            if !(1..=12).contains(&hour) {
                return Err(CivilError::InvalidTime);
            }
            hour = hour % 12 + if pm { 12 } else { 0 };
        }
        Self::new(hour, minute)
    }

    /// The hour, from 0 through 23.
    pub fn hour(self) -> u8 {
        self.hour
    }

    /// The minute.
    pub fn minute(self) -> u8 {
        self.minute
    }
}

impl fmt::Display for CivilTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl fmt::Debug for CivilTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The value of at most four ASCII digits.
fn number(digits: Option<&[u8]>) -> Result<u16, CivilError> {
    let digits = digits.ok_or(CivilError::Malformed)?;
    digits.iter().try_fold(0_u16, |value, byte| {
        if !byte.is_ascii_digit() {
            return Err(CivilError::Malformed);
        }
        Ok(value * 10 + u16::from(byte - b'0'))
    })
}

/// Why a date or time is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CivilError {
    /// The text is not `YYYY-MM-DD` or `HH:MM`.
    Malformed,
    /// The calendar does not contain this day.
    InvalidDate,
    /// The clock does not contain this time.
    InvalidTime,
}

impl fmt::Display for CivilError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "the text is not YYYY-MM-DD or HH:MM",
            Self::InvalidDate => "the calendar does not contain this date",
            Self::InvalidTime => "the clock does not contain this time",
        })
    }
}

impl std::error::Error for CivilError {}
