//! Pure RFC 3339 `date-time` / `full-date` and ISO 8601 `YYYY-MM-DD` calendar validation.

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

/// Returns `true` when `text` is a valid OKF v0.3 timestamp: an RFC 3339 `date-time` with a
/// timezone offset or a `full-date` (`YYYY-MM-DD`) (`SPEC.md` Section 5).
#[must_use]
pub fn is_okf_timestamp(text: &str) -> bool {
    is_rfc3339_date_time(text) || is_iso_full_date(text)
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

fn parse_date_time(text: &str) -> Option<()> {
    let bytes = text.as_bytes();
    let date_text = text.get(..10)?;
    parse_full_date(date_text)?;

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
    if bytes.get(cursor) == Some(&b'.') {
        cursor = cursor.checked_add(1)?;
        let fraction_start = cursor;
        while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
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

    Some(())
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
    use super::{is_iso_full_date, is_okf_timestamp, is_rfc3339_date_time};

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
}
