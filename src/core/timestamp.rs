//! Pure RFC 3339 `date-time` / `full-date` and ISO 8601 `YYYY-MM-DD` calendar validation and
//! UTC instant parsing/comparison (`SPEC.md` Section 5).

const SECONDS_PER_DAY: i64 = 86_400;
const NANOS_PER_SECOND: u32 = 1_000_000_000;
const ATTOSECS_PER_NANO: u64 = 1_000_000_000;
const FIRST_FRACTION_ATTOSEC_SCALE: u64 = 100_000_000_000_000_000;

/// Canonical UTC instant parsed from an OKF v0.3 RFC 3339 `date-time` or `full-date`
/// (`YYYY-MM-DD`, interpreted as UTC `00:00:00Z`), or constructed from explicit Unix timestamp
/// components (`SPEC.md` Section 5).
///
/// Implements exact UTC chronological ordering (`Ord`) across timezone offsets, fractional
/// seconds (up to attosecond precision), Gregorian leap years, and RFC 3339 leap seconds (`:60`
/// at UTC `23:59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTimestamp {
    unix_seconds: i64,
    is_leap_second: bool,
    subsec_attosecs: u64,
}

impl UtcTimestamp {
    /// Parses an OKF v0.3 timestamp (`YYYY-MM-DD` or RFC 3339 `date-time` with timezone offset)
    /// into a canonical UTC instant (`SPEC.md` Section 5).
    ///
    /// Date-only values (`YYYY-MM-DD`) are interpreted as UTC `00:00:00Z` on that calendar date.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        parse_okf_timestamp(text)
    }

    /// Constructs a UTC instant from Unix epoch seconds (seconds since `1970-01-01T00:00:00Z`,
    /// negative before the Unix epoch) and sub-second nanoseconds (`0..1_000_000_000`).
    ///
    /// Returns `None` when `subsec_nanos >= 1_000_000_000`.
    #[must_use]
    pub const fn from_unix_secs_nanos(unix_seconds: i64, subsec_nanos: u32) -> Option<Self> {
        if subsec_nanos >= NANOS_PER_SECOND {
            return None;
        }
        Some(Self {
            unix_seconds,
            is_leap_second: false,
            subsec_attosecs: (subsec_nanos as u64) * ATTOSECS_PER_NANO,
        })
    }

    /// Constructs a UTC instant from explicit UTC calendar date and time components.
    ///
    /// Returns `None` if the date is not a valid Gregorian calendar date or the time components
    /// are out of RFC 3339 bounds.
    #[must_use]
    pub fn from_utc_ymd_hms(
        year: u16,
        month: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
    ) -> Option<Self> {
        if !is_calendar_date(year, month, day) || hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        if second == 60 && (hour != 23 || minute != 59) {
            return None;
        }
        let unix_seconds = utc_seconds_from_parts((year, month, day), hour, minute, second, 0)?;
        Some(Self {
            unix_seconds,
            is_leap_second: second == 60,
            subsec_attosecs: 0,
        })
    }

    /// Returns whole seconds relative to `1970-01-01T00:00:00Z`.
    ///
    /// For an RFC 3339 leap second (`23:59:60Z`), returns the Unix second of `23:59:59Z` while
    /// [`Self::is_leap_second`] returns `true`.
    #[must_use]
    pub const fn unix_seconds(self) -> i64 {
        self.unix_seconds
    }

    /// Returns whole nanoseconds within the second (`0..1_000_000_000`).
    #[must_use]
    pub const fn subsec_nanos(self) -> u32 {
        (self.subsec_attosecs / ATTOSECS_PER_NANO) as u32
    }

    /// Returns `true` when this instant represents an RFC 3339 leap second (`23:59:60Z`).
    #[must_use]
    pub const fn is_leap_second(self) -> bool {
        self.is_leap_second
    }
}

/// Returns `true` when `text` is an ISO 8601 calendar date in exact `YYYY-MM-DD` form with a
/// valid month (01-12), day (01-31 within the month), and leap-year aware February.
#[must_use]
pub fn is_iso_full_date(text: &str) -> bool {
    parse_full_date(text).is_some()
}

/// Returns `true` when `text` is a strict RFC 3339 `date-time` with a timezone offset
/// (`Z`/`z` or `+/-HH:MM`), such as `2026-06-30T14:00:00Z`, `2026-06-30 14:00:00Z`, or
/// `2026-06-30T14:00:00.123+09:00`.
///
/// Date-time values without a timezone offset are rejected (`SPEC.md` Section 5).
#[must_use]
pub fn is_rfc3339_date_time(text: &str) -> bool {
    parse_date_time(text).is_some()
}

/// Parses an OKF v0.3 timestamp (`YYYY-MM-DD` or RFC 3339 `date-time` with timezone offset)
/// into a canonical [`UtcTimestamp`] (`SPEC.md` Section 5).
///
/// Date-only values (`YYYY-MM-DD`) are interpreted as UTC `00:00:00Z` on that calendar date.
#[must_use]
pub fn parse_okf_timestamp(text: &str) -> Option<UtcTimestamp> {
    if let Some(instant) = parse_date_time(text) {
        return Some(instant);
    }
    let date = parse_full_date(text)?;
    let unix_seconds = utc_seconds_from_parts(date, 0, 0, 0, 0)?;
    Some(UtcTimestamp {
        unix_seconds,
        is_leap_second: false,
        subsec_attosecs: 0,
    })
}

/// Returns `true` when `text` is a valid OKF v0.3 timestamp: an RFC 3339 `date-time` with a
/// timezone offset or a `full-date` (`YYYY-MM-DD`) (`SPEC.md` Section 5).
#[must_use]
pub fn is_okf_timestamp(text: &str) -> bool {
    parse_okf_timestamp(text).is_some()
}

type FullDate = (u16, u16, u16);

fn parse_full_date(text: &str) -> Option<FullDate> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 {
        return None;
    }
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = digits(bytes, 0, 4)?;
    let month = digits(bytes, 5, 2)?;
    let day = digits(bytes, 8, 2)?;
    is_calendar_date(year, month, day).then_some((year, month, day))
}

fn parse_date_time(text: &str) -> Option<UtcTimestamp> {
    let bytes = text.as_bytes();
    let date_text = text.get(..10)?;
    let date = parse_full_date(date_text)?;

    // RFC 3339 Section 5.6 permits 'T', 't', or a single ASCII space separator.
    if !matches!(bytes.get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }

    if bytes.get(13) != Some(&b':') || bytes.get(16) != Some(&b':') {
        return None;
    }
    let hour = digits(bytes, 11, 2)?;
    let minute = digits(bytes, 14, 2)?;
    let second = digits(bytes, 17, 2)?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }

    let mut cursor: usize = 19;
    let mut subsec_attosecs: u64 = 0;
    if bytes.get(cursor) == Some(&b'.') {
        cursor = cursor.checked_add(1)?;
        let fraction_start = cursor;
        let mut scale = FIRST_FRACTION_ATTOSEC_SCALE;
        while let Some(&byte) = bytes.get(cursor) {
            if !byte.is_ascii_digit() {
                break;
            }
            if scale > 0 {
                let digit = u64::from(byte - b'0');
                subsec_attosecs = subsec_attosecs.checked_add(digit.checked_mul(scale)?)?;
                scale /= 10;
            }
            cursor = cursor.checked_add(1)?;
        }
        if cursor == fraction_start {
            return None;
        }
    }

    let offset_minutes: i32 = match bytes.get(cursor) {
        Some(b'Z' | b'z') if cursor.checked_add(1)? == bytes.len() => 0,
        Some(sign @ (b'+' | b'-')) => {
            if bytes.get(cursor.checked_add(3)?) != Some(&b':')
                || cursor.checked_add(6)? != bytes.len()
            {
                return None;
            }
            let offset_hour = digits(bytes, cursor.checked_add(1)?, 2)?;
            let offset_minute = digits(bytes, cursor.checked_add(4)?, 2)?;
            if offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            let total = i32::from(offset_hour) * 60 + i32::from(offset_minute);
            if *sign == b'-' { -total } else { total }
        }
        _ => return None,
    };

    // RFC 3339 Section 5.6: leap second 60 is only valid at UTC 23:59.
    if second == 60 {
        let local_minutes = i32::from(hour) * 60 + i32::from(minute);
        let utc_minutes = (local_minutes - offset_minutes).rem_euclid(1440);
        if utc_minutes != 23 * 60 + 59 {
            return None;
        }
    }

    let unix_seconds = utc_seconds_from_parts(date, hour, minute, second, offset_minutes)?;
    Some(UtcTimestamp {
        unix_seconds,
        is_leap_second: second == 60,
        subsec_attosecs,
    })
}

fn utc_seconds_from_parts(
    (year, month, day): FullDate,
    hour: u16,
    minute: u16,
    second: u16,
    offset_minutes: i32,
) -> Option<i64> {
    let days = days_from_civil(i64::from(year), i64::from(month), i64::from(day));
    let second_in_minute = if second == 60 { 59 } else { second };
    let local_time_seconds =
        i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second_in_minute);
    let offset_seconds = i64::from(offset_minutes).checked_mul(60)?;
    days.checked_mul(SECONDS_PER_DAY)?
        .checked_add(local_time_seconds)?
        .checked_sub(offset_seconds)
}

/// Converts a validated proleptic Gregorian calendar date to days since `1970-01-01`
/// (Howard Hinnant's civil-from-days inverse algorithm, exact for years `0000..=9999`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn digits(bytes: &[u8], start: usize, len: usize) -> Option<u16> {
    let end = start.checked_add(len)?;
    let slice = bytes.get(start..end)?;
    let mut value = 0u16;
    for byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u16::from(byte - b'0'))?;
    }
    Some(value)
}

fn is_calendar_date(year: u16, month: u16, day: u16) -> bool {
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return false,
    };
    day <= days_in_month
}

fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

#[cfg(test)]
mod tests {
    use super::{
        UtcTimestamp, is_iso_full_date, is_okf_timestamp, is_rfc3339_date_time, parse_okf_timestamp,
    };

    #[test]
    fn full_date_accepts_calendar_dates_with_leap_years() {
        for valid in [
            "2026-06-30",
            "2024-02-29",
            "2000-02-29",
            "1999-12-31",
            "0000-01-01",
        ] {
            assert!(
                is_iso_full_date(valid),
                "{valid} should be a valid full-date"
            );
        }
        for invalid in [
            "2026-13-01",
            "2026-00-10",
            "2026-01-00",
            "2026-01-32",
            "2023-02-29",
            "1900-02-29",
            "2026-04-31",
            "2026-6-30",
            "26-06-30",
            "2026/06/30",
            "2026-06-30T00:00:00Z",
            " 2026-06-30",
            "2026-06-30 ",
            "",
        ] {
            assert!(!is_iso_full_date(invalid), "{invalid} should be invalid");
        }
    }

    #[test]
    fn date_time_requires_timezone_offset() {
        for valid in [
            "2026-06-30T14:00:00Z",
            "2026-06-30T14:00:00z",
            "2026-06-30t14:00:00Z",
            "2026-06-30 14:00:00Z",
            "2026-06-30 14:00:00+09:00",
            "2026-06-30T14:00:00+09:00",
            "2026-06-30T14:00:00-05:30",
            "2026-06-30T14:00:00.123+00:00",
            "2026-06-30T23:59:60Z",
            "1990-12-31T15:59:60-08:00",
            "1991-01-01T08:59:60+09:00",
            "2024-02-29T00:00:00Z",
        ] {
            assert!(is_rfc3339_date_time(valid), "{valid} should be valid");
        }
        for invalid in [
            "2026-06-30T14:00:00",
            "2026-06-30 14:00:00",
            "2026-06-30  14:00:00Z",
            "2026-06-30T14:00Z",
            "2026-06-30T14:00:00+0900",
            "2026-06-30T14:00:00+09",
            "2026-06-30T14:00:00+24:00",
            "2026-06-30T14:00:00+09:60",
            "2026-06-30T24:00:00Z",
            "2026-06-30T14:60:00Z",
            "2026-06-30T14:00:60Z",
            "2026-06-30T14:00:61Z",
            "2026-06-30T14:00:00.Z",
            "2026-06-30T14:00:00Z ",
            "2023-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2026-06-30",
        ] {
            assert!(
                !is_rfc3339_date_time(invalid),
                "{invalid} should be invalid"
            );
        }
    }

    #[test]
    fn okf_timestamp_accepts_both_forms() {
        assert!(is_okf_timestamp("2026-06-30"));
        assert!(is_okf_timestamp("2026-06-30T14:00:00Z"));
        assert!(!is_okf_timestamp("2026-06-30T14:00:00"));
        assert!(!is_okf_timestamp("yesterday"));
        assert!(!is_okf_timestamp(""));
    }

    #[test]
    fn utc_timestamp_compares_offsets_full_dates_fractions_and_leap_seconds() {
        let epoch = parse_okf_timestamp("1970-01-01T00:00:00Z").expect("unix epoch");
        assert_eq!(epoch.unix_seconds(), 0);
        assert_eq!(epoch.subsec_nanos(), 0);
        assert!(!epoch.is_leap_second());
        assert_eq!(UtcTimestamp::from_unix_secs_nanos(0, 0), Some(epoch));
        assert_eq!(UtcTimestamp::from_unix_secs_nanos(0, 1_000_000_000), None);
        assert_eq!(
            UtcTimestamp::from_utc_ymd_hms(1970, 1, 1, 0, 0, 0),
            Some(epoch)
        );
        assert_eq!(UtcTimestamp::from_utc_ymd_hms(2023, 2, 29, 0, 0, 0), None);
        assert_eq!(UtcTimestamp::from_utc_ymd_hms(2026, 6, 30, 12, 0, 60), None);

        // Date-only equals UTC 00:00:00Z and equivalent timezone-shifted date-times.
        let date_only = UtcTimestamp::parse("2026-06-30").expect("full-date");
        let utc_midnight = UtcTimestamp::parse("2026-06-30T00:00:00Z").expect("utc midnight");
        let tokyo_morning = UtcTimestamp::parse("2026-06-30T09:00:00+09:00").expect("+09:00");
        let est_evening = UtcTimestamp::parse("2026-06-29T19:00:00-05:00").expect("-05:00");
        assert_eq!(date_only, utc_midnight);
        assert_eq!(date_only, tokyo_morning);
        assert_eq!(date_only, est_evening);

        // Pre-epoch date and year-boundary offset crossing.
        let before_epoch = UtcTimestamp::parse("1969-12-31T23:59:59Z").expect("pre-epoch");
        assert_eq!(before_epoch.unix_seconds(), -1);
        assert!(before_epoch < epoch);
        assert_eq!(
            UtcTimestamp::parse("2025-12-31T20:00:00-05:00"),
            UtcTimestamp::parse("2026-01-01T01:00:00Z")
        );
        assert_eq!(
            UtcTimestamp::parse("2026-01-01T01:00:00+05:00"),
            UtcTimestamp::parse("2025-12-31T20:00:00Z")
        );

        // Fractional seconds comparison including trailing zeros and sub-nanosecond digits.
        let f_zero = UtcTimestamp::parse("2026-06-30T14:00:00Z").expect("no frac");
        let f_zero_dot = UtcTimestamp::parse("2026-06-30T14:00:00.000Z").expect(".000");
        let f_sub_nano = UtcTimestamp::parse("2026-06-30T14:00:00.0000000001Z").expect("0.1ns");
        let f_one_nano = UtcTimestamp::parse("2026-06-30T14:00:00.000000001Z").expect("1ns");
        let f_half = UtcTimestamp::parse("2026-06-30T14:00:00.5Z").expect(".5");
        let f_half_padded = UtcTimestamp::parse("2026-06-30T14:00:00.500000Z").expect(".500000");
        assert_eq!(f_zero, f_zero_dot);
        assert!(f_zero < f_sub_nano);
        assert!(f_sub_nano < f_one_nano);
        assert_eq!(f_one_nano.subsec_nanos(), 1);
        assert!(f_one_nano < f_half);
        assert_eq!(f_half, f_half_padded);
        assert_eq!(f_half.subsec_nanos(), 500_000_000);

        // Leap second ordering across timezone offsets.
        let before_leap = UtcTimestamp::parse("1990-12-31T23:59:59.999Z").expect("before leap");
        let leap_utc = UtcTimestamp::parse("1990-12-31T23:59:60Z").expect("leap utc");
        let leap_pst = UtcTimestamp::parse("1990-12-31T15:59:60-08:00").expect("leap -08:00");
        let leap_jst = UtcTimestamp::parse("1991-01-01T08:59:60+09:00").expect("leap +09:00");
        let leap_half = UtcTimestamp::parse("1990-12-31T23:59:60.5Z").expect("leap .5");
        let after_leap = UtcTimestamp::parse("1991-01-01T00:00:00Z").expect("after leap");
        assert!(leap_utc.is_leap_second());
        assert_eq!(leap_utc, leap_pst);
        assert_eq!(leap_utc, leap_jst);
        assert!(before_leap < leap_utc);
        assert!(leap_utc < leap_half);
        assert!(leap_half < after_leap);
    }
}
