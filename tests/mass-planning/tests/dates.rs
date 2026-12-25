//! T3.6 acceptance tests for local calendar dates and times.

use domain::civil::{CivilDate, CivilError, CivilTime, TypedDateError};

fn date(text: &str) -> CivilDate {
    CivilDate::parse(text).expect("date")
}

#[test]
fn a_date_parses_and_prints_year_month_day() {
    let parsed = date("2026-03-07");
    assert_eq!((parsed.year(), parsed.month(), parsed.day()), (2026, 3, 7));
    assert_eq!(parsed.to_string(), "2026-03-07");
    assert_eq!(CivilDate::new(2026, 3, 7), Ok(parsed));
    assert_eq!(date("0033-04-03").to_string(), "0033-04-03");
}

#[test]
fn impossible_and_misspelled_dates_are_refused() {
    for text in [
        "2023-02-29",
        "1900-02-29",
        "2026-00-01",
        "2026-13-01",
        "2026-04-31",
        "2026-01-00",
    ] {
        assert_eq!(
            CivilDate::parse(text),
            Err(CivilError::InvalidDate),
            "{text}"
        );
    }
    for text in [
        "",
        "2026-1-01",
        "2026/01/01",
        "2026-01-01 ",
        "+026-01-01",
        "２026-01-01",
        "2026-01-é",
    ] {
        assert_eq!(CivilDate::parse(text), Err(CivilError::Malformed), "{text}");
    }
    assert_eq!(CivilDate::new(10_000, 1, 1), Err(CivilError::InvalidDate));
    assert!(CivilDate::parse("2000-02-29").is_ok());
}

#[test]
fn the_preceding_day_crosses_month_and_year_ends() {
    for (day, previous) in [
        ("2024-03-01", "2024-02-29"),
        ("2026-03-01", "2026-02-28"),
        ("1900-03-01", "1900-02-28"),
        ("2000-03-01", "2000-02-29"),
        ("2027-01-01", "2026-12-31"),
        ("2026-05-01", "2026-04-30"),
        ("2026-05-02", "2026-05-01"),
    ] {
        assert_eq!(date(day).previous(), Some(date(previous)), "{day}");
    }
    assert_eq!(date("0000-01-01").previous(), None);
}

#[test]
fn dates_order_by_year_then_month_then_day_and_know_sundays() {
    assert!(date("2025-12-31") < date("2026-01-01"));
    assert!(date("2026-01-31") < date("2026-02-01"));
    assert!(date("2026-12-27").is_sunday());
    assert!(date("1969-12-28").is_sunday());
    assert!(!date("2026-12-26").is_sunday());
}

#[test]
fn a_time_parses_prints_orders_and_refuses_impossible_values() {
    let evening = CivilTime::parse("18:05").expect("time");
    assert_eq!((evening.hour(), evening.minute()), (18, 5));
    assert_eq!(evening.to_string(), "18:05");
    assert!(CivilTime::parse("06:00").expect("time") < evening);
    for text in ["24:00", "12:60"] {
        assert_eq!(
            CivilTime::parse(text),
            Err(CivilError::InvalidTime),
            "{text}"
        );
    }
    for text in ["6:00", "06-00", "06:00:00", "", "aa:bb", "é:00"] {
        assert_eq!(CivilTime::parse(text), Err(CivilError::Malformed), "{text}");
    }
}

#[test]
fn a_time_is_read_however_an_operator_types_it() {
    for (typed, stored) in [
        ("6", "06:00"),
        (" 6:00 ", "06:00"),
        ("18:00", "18:00"),
        ("18.30", "18:30"),
        ("1830", "18:30"),
        ("630", "06:30"),
        ("6:00 PM", "18:00"),
        ("6pm", "18:00"),
        ("6 p.m.", "18:00"),
        ("6:15 am", "06:15"),
        ("12 AM", "00:00"),
        ("12:05 PM", "12:05"),
        ("12 NN", "12:00"),
        ("5:30 p.m", "17:30"),
        ("5:30 a.m", "05:30"),
        ("0", "00:00"),
    ] {
        let read = CivilTime::from_typed(typed).map(|time| time.to_string());
        assert_eq!(read.as_deref(), Ok(stored), "{typed}");
    }
}

#[test]
fn text_that_is_not_a_time_is_refused() {
    for typed in [
        "", " ", "pm", "six", "6:", "6:5", "6:000", "006", "12345", "6::00", "é", "-6",
    ] {
        assert_eq!(
            CivilTime::from_typed(typed),
            Err(CivilError::Malformed),
            "{typed}"
        );
    }
    for typed in ["24", "18 pm", "0 am", "6 nn", "6:60", "99:00"] {
        assert_eq!(
            CivilTime::from_typed(typed),
            Err(CivilError::InvalidTime),
            "{typed}"
        );
    }
}

#[test]
fn a_date_is_read_in_the_forms_ordo_shows_and_operators_write() {
    for typed in [
        "22 Nov 2026",
        "Sun 22 Nov 2026",
        "Nov 22, 2026",
        " sunday, 22 november 2026 ",
        "November 22 2026",
        "Sun. 22 Nov. 2026",
        "2026-11-22",
        "2026/11/22",
    ] {
        assert_eq!(
            CivilDate::from_typed(typed),
            Ok(date("2026-11-22")),
            "{typed}"
        );
    }
    assert_eq!(CivilDate::from_typed("2026-11-5"), Ok(date("2026-11-05")));
}

#[test]
fn a_refused_date_says_why() {
    for (typed, said) in [
        (
            "11/12/2026",
            "the day and the month could be either way round; type it like 22 Nov 2026",
        ),
        ("31 Nov 2026", "November has 30 days"),
        ("2027-02-29", "February 2027 has 28 days"),
        ("Mon 22 Nov 2026", "22 Nov 2026 is a Sunday"),
        ("22 Nov", "type a date like 22 Nov 2026"),
        ("22 Nov 26", "type a date like 22 Nov 2026"),
        ("2026-13-01", "type a date like 22 Nov 2026"),
        ("22 No 2026", "type a date like 22 Nov 2026"),
        ("", "type a date like 22 Nov 2026"),
    ] {
        let refused = CivilDate::from_typed(typed).map_err(|error| error.to_string());
        assert_eq!(refused.err().as_deref(), Some(said), "{typed}");
    }
    assert_eq!(
        CivilDate::from_typed("22/11/2026"),
        Err(TypedDateError::Unclear)
    );
}
