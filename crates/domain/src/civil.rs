//! Local calendar dates and times of day, with no time zone.
//!
//! A Celebration's day and a Mass plan's schedule are wall-clock values in the
//! Parish's own place, so they are never converted.

use std::fmt;

use crate::identity::{days_from_civil, days_in_month};

/// The last year the four-digit text form can spell.
const LAST_YEAR: u16 = 9999;

/// Month names in calendar order.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// Weekday names from Sunday.
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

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

    /// Reads a date as an operator types it: `22 Nov 2026`,
    /// `Sun 22 Nov 2026`, `November 22, 2026` or `2026-11-5`. A weekday,
    /// when typed, has to be the date's own.
    pub fn from_typed(text: &str) -> Result<Self, TypedDateError> {
        let text = text.replace(',', " ");
        let mut words: Vec<&str> = text
            .split_whitespace()
            .map(|word| word.trim_end_matches('.'))
            .filter(|word| !word.is_empty())
            .collect();
        if let [only] = words.as_slice() {
            return numeric(only);
        }
        let weekday = words.first().and_then(|word| named(&WEEKDAYS, word));
        if weekday.is_some() {
            words.remove(0);
        }
        let [first, second, year] = words.as_slice() else {
            return Err(TypedDateError::Unreadable);
        };
        let (month, day) = match (named(&MONTHS, first), named(&MONTHS, second)) {
            (Some(month), _) => (month, second),
            (None, Some(month)) => (month, first),
            (None, None) => return Err(TypedDateError::Unreadable),
        };
        let date = typed_day(year, month + 1, day)?;
        if weekday.is_some_and(|weekday| weekday != date.weekday()) {
            return Err(TypedDateError::WrongWeekday(date));
        }
        Ok(date)
    }

    /// The year.
    pub fn year(self) -> u16 {
        self.year
    }

    /// The month, from 1.
    pub fn month(self) -> u8 {
        self.month
    }

    /// The English name of the month.
    pub fn month_name(self) -> &'static str {
        let at = usize::from(self.month).checked_sub(1);
        let name = at.and_then(|at| MONTHS.get(at));
        name.copied().unwrap_or_default()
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
        self.weekday() == 0
    }

    /// The day of the week, from 0 for Sunday.
    fn weekday(self) -> usize {
        let days = days_from_civil(
            i64::from(self.year),
            u32::from(self.month),
            u32::from(self.day),
        );
        // Day 0, 1970-01-01, was a Thursday.
        usize::try_from((days + 4).rem_euclid(7)).unwrap_or_default()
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

    /// Reads a time as an operator types it: `6`, `6:00 PM`, `6pm`, `12 NN`,
    /// `18.30` or `1830`. Without AM or PM the hour is on the 24-hour clock.
    pub fn from_typed(text: &str) -> Result<Self, CivilError> {
        const HALVES: [(&str, bool); 9] = [
            ("a.m.", false),
            ("p.m.", true),
            ("a.m", false),
            ("p.m", true),
            ("nn", true),
            ("am", false),
            ("pm", true),
            ("a", false),
            ("p", true),
        ];
        let typed: String = text.split_whitespace().collect();
        let typed = typed.to_ascii_lowercase();
        let half = HALVES
            .iter()
            .find_map(|(end, pm)| Some((typed.strip_suffix(end)?, *end, *pm)));
        let clock = half.map_or(typed.as_str(), |(clock, ..)| clock);
        let (hour, minute) = match clock.split_once([':', '.']) {
            Some((hour, minute)) if minute.len() == 2 => (hour, minute),
            Some(_) => return Err(CivilError::Malformed),
            // `006` is no time anyone writes.
            None if clock.len() == 3 && clock.starts_with('0') => {
                return Err(CivilError::Malformed);
            }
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
        if let Some((_, end, pm)) = half {
            // `NN` is noon, so only twelve takes it.
            if !(1..=12).contains(&hour) || (end == "nn" && hour != 12) {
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

/// Where `word` stands in `names`, written whole or cut to three letters or
/// more.
fn named(names: &[&str], word: &str) -> Option<usize> {
    if word.len() < 3 {
        return None;
    }
    names.iter().position(|name| {
        let start = name.get(..word.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(word))
    })
}

/// A date typed as one word of digits, which has to lead with its year.
fn numeric(word: &str) -> Result<CivilDate, TypedDateError> {
    let parts: Vec<&str> = word.split(['-', '/', '.']).collect();
    match parts.as_slice() {
        [year, month, day] if year.len() == 4 => {
            let month = number(Some(month.as_bytes())).ok();
            let month = month.and_then(|month| u8::try_from(month).ok());
            typed_day(year, month.map_or(0, usize::from), day)
        }
        [_, _, year] if year.len() == 4 => Err(TypedDateError::Unclear),
        _ => Err(TypedDateError::Unreadable),
    }
}

/// The day `day` of month `month`, from 1, of the four-digit `year`.
fn typed_day(year: &str, month: usize, day: &str) -> Result<CivilDate, TypedDateError> {
    let month = u8::try_from(month).ok();
    let month = month.filter(|month| (1..=12).contains(month));
    let month = month.ok_or(TypedDateError::Unreadable)?;
    if year.len() != 4 || !(1..=2).contains(&day.len()) {
        return Err(TypedDateError::Unreadable);
    }
    let read =
        |digits: &str| number(Some(digits.as_bytes())).map_err(|_| TypedDateError::Unreadable);
    let (year, day) = (read(year)?, read(day)?);
    let date = u8::try_from(day).ok();
    let date = date.and_then(|day| CivilDate::new(year, month, day).ok());
    date.ok_or(TypedDateError::NoSuchDay { year, month })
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

/// Why a typed date is refused, in words the operator can act on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypedDateError {
    /// No date can be made of the text.
    Unreadable,
    /// Numbers that lead with the day in one country and the month in another.
    Unclear,
    /// The month is shorter than the day typed.
    NoSuchDay {
        /// The year typed.
        year: u16,
        /// The month typed, from 1.
        month: u8,
    },
    /// The weekday typed is not the date's, which is this one.
    WrongWeekday(CivilDate),
}

impl fmt::Display for TypedDateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let month_name = |month: u8| {
            let at = usize::from(month).checked_sub(1);
            at.and_then(|at| MONTHS.get(at))
                .copied()
                .unwrap_or_default()
        };
        match *self {
            Self::Unreadable => f.write_str("type a date like 22 Nov 2026"),
            Self::Unclear => f.write_str(
                "the day and the month could be either way round; type it like 22 Nov 2026",
            ),
            Self::NoSuchDay { year, month } => {
                let days = days_in_month(u32::from(year), u32::from(month));
                let name = month_name(month);
                match month {
                    2 => write!(f, "{name} {year} has {days} days"),
                    _ => write!(f, "{name} has {days} days"),
                }
            }
            Self::WrongWeekday(date) => {
                let month = month_name(date.month);
                let month = month.get(..3).unwrap_or(month);
                let weekday = WEEKDAYS.get(date.weekday()).copied().unwrap_or_default();
                write!(f, "{} {month} {} is a {weekday}", date.day, date.year)
            }
        }
    }
}

impl std::error::Error for TypedDateError {}
