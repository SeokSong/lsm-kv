// written by Claude from md/OPENF1.md: the code in time.rs has to pass these.
// expected values from python: datetime.fromisoformat(text).timestamp() x 1e6
use super::*;

#[test]
fn the_unix_epoch_is_zero() {
    assert_eq!(parse_date("1970-01-01T00:00:00+00:00"), Some(0));
}

#[test]
fn a_session_start_without_a_fraction() {
    // Spa 2023 qualifying, session 9135's date_start
    assert_eq!(
        parse_date("2023-07-28T15:00:00+00:00"),
        Some(1_690_556_400_000_000)
    );
}

#[test]
fn microseconds_are_kept() {
    // lap 1's date_start in session 9135
    assert_eq!(
        parse_date("2023-07-28T15:11:48.141000+00:00"),
        Some(1_690_557_108_141_000)
    );
}

#[test]
fn a_shorter_fraction_is_the_same_time() {
    // ".141" is 141 ms, the same as ".141000"
    assert_eq!(
        parse_date("2023-07-28T15:11:48.141+00:00"),
        Some(1_690_557_108_141_000)
    );
    assert_eq!(
        parse_date("2023-07-28T15:11:48.5+00:00"),
        Some(1_690_557_108_500_000)
    );
}

#[test]
fn an_offset_is_taken_off() {
    // 17:11 at +02:00 is 15:11 UTC
    assert_eq!(
        parse_date("2023-07-28T17:11:48.141000+02:00"),
        Some(1_690_557_108_141_000)
    );
}

#[test]
fn z_means_utc() {
    assert_eq!(
        parse_date("2000-01-01T00:00:00Z"),
        Some(946_684_800_000_000)
    );
}

#[test]
fn a_leap_day() {
    assert_eq!(
        parse_date("2024-02-29T23:59:59.999999+00:00"),
        Some(1_709_251_199_999_999)
    );
}

#[test]
fn every_real_date_in_the_test_data_parses_and_goes_forward() {
    // the saved car data: ~1,450 dates, each later than the one before
    let text: &str = include_str!("../../../testdata/openf1/9135/1/car_data.json");
    let mut previous: i64 = i64::MIN;
    let mut count: usize = 0;
    for part in text.split("\"date\":\"").skip(1) {
        let date: &str = &part[..part.find('"').unwrap()];
        let us: i64 = parse_date(date).unwrap_or_else(|| panic!("{date}"));
        assert!(us > previous, "{date}");
        previous = us;
        count += 1;
    }
    assert!(count > 1000, "{count}");
}

#[test]
fn not_a_date_is_none() {
    for text in [
        "",
        "yesterday",
        "2023-07-28",                 // no time
        "2023-07-28 15:00:00+00:00",  // a space, not T
        "2023-13-28T15:00:00+00:00",  // month 13
        "2023-07-32T15:00:00+00:00",  // day 32
        "2023-07-28T25:00:00+00:00",  // hour 25
        "2023-07-28T15:00:00",        // no offset
        "2023-07-28T15:00:00.+00:00", // a dot with no digits
        "2023-07-28T15:00:00+0000",   // offset without the colon
    ] {
        assert_eq!(parse_date(text), None, "{text:?}");
    }
}
