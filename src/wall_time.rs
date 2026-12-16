//! The wall clock as RFC 3339 text, which a capture's `timestamp` is, and
//! the text read back. Only what the toolkit writes and reads is here: UTC
//! out, with nanoseconds, and any offset in.
//!
//! This was `chrono`, which the toolkit used for nothing else and which
//! RUSTSEC-2026-0543 lists as unmaintained. The calendar arithmetic is
//! Howard Hinnant's days-from-civil algorithm, exact for every date in the
//! proleptic Gregorian calendar.

use std::time::{SystemTime, UNIX_EPOCH};

const NANOS_PER_SECOND: i128 = 1_000_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// Now, as `2026-12-15T21:34:56.123456789+00:00`.
pub(crate) fn now_rfc3339() -> String {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i128::try_from(d.as_nanos()).unwrap_or(0));
    rfc3339_of(since)
}

/// `unix_ns`, nanoseconds since 1970-01-01T00:00:00Z, as RFC 3339 in UTC.
pub(crate) fn rfc3339_of(unix_ns: i128) -> String {
    let seconds = unix_ns.div_euclid(NANOS_PER_SECOND);
    let nanos = unix_ns.rem_euclid(NANOS_PER_SECOND);
    let days = seconds.div_euclid(SECONDS_PER_DAY);
    let in_day = seconds.rem_euclid(SECONDS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{nanos:09}+00:00",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    )
}

/// Days since 1970-01-01 of a date, in the proleptic Gregorian calendar.
fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The date of a day count since 1970-01-01.
fn civil_from_days(days: i128) -> (i128, i128, i128) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month, day)
}

fn days_in_month(year: i128, month: i128) -> i128 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A fixed number of ASCII digits at the front of `text`, and the rest.
fn digits(text: &str, count: usize) -> Option<(i128, &str)> {
    let (head, rest) = text.split_at_checked(count)?;
    head.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| head.parse().ok().map(|n| (n, rest)))?
}

/// `text`, an RFC 3339 date and time with any offset, as nanoseconds since
/// 1970-01-01T00:00:00Z, or `None` when it isn't one or doesn't fit a signed
/// 64-bit count of nanoseconds, as a capture's wall clock does.
pub(crate) fn unix_ns_of(text: &str) -> Option<i64> {
    let (year, rest) = digits(text, 4)?;
    let rest = rest.strip_prefix('-')?;
    let (month, rest) = digits(rest, 2)?;
    let rest = rest.strip_prefix('-')?;
    let (day, rest) = digits(rest, 2)?;
    let rest = rest.strip_prefix(['T', 't', ' '])?;
    let (hour, rest) = digits(rest, 2)?;
    let rest = rest.strip_prefix(':')?;
    let (minute, rest) = digits(rest, 2)?;
    let rest = rest.strip_prefix(':')?;
    let (second, mut rest) = digits(rest, 2)?;
    let mut nanos = 0_i128;
    if let Some(fraction) = rest.strip_prefix('.') {
        let length = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if length == 0 {
            return None;
        }
        // Past nanoseconds is dropped, as a clock can't tell it.
        let kept = &fraction[..length.min(9)];
        nanos = kept.parse::<i128>().ok()? * 10_i128.pow(u32::try_from(9 - kept.len()).ok()?);
        rest = &fraction[length..];
    }
    let offset_seconds = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let (hours, tail) = digits(&rest[1..], 2)?;
            let (minutes, tail) = digits(tail.strip_prefix(':')?, 2)?;
            if !tail.is_empty() || hours > 23 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        }
    };
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        // A leap second is read as the second it ends.
        || second > 60
    {
        return None;
    }
    let seconds =
        days_from_civil(year, month, day) * SECONDS_PER_DAY + hour * 3600 + minute * 60 + second
            - offset_seconds;
    i64::try_from(seconds * NANOS_PER_SECOND + nanos).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_instants_are_written_as_chrono_wrote_them() {
        assert_eq!(rfc3339_of(0), "1970-01-01T00:00:00.000000000+00:00");
        assert_eq!(
            rfc3339_of(1_700_000_000_123_456_789),
            "2023-11-14T22:13:20.123456789+00:00"
        );
        // A leap day, the end of a century that isn't a leap year, and one that is.
        assert_eq!(
            rfc3339_of(1_709_164_800_000_000_000),
            "2024-02-29T00:00:00.000000000+00:00"
        );
        assert_eq!(
            rfc3339_of(951_782_400_000_000_000),
            "2000-02-29T00:00:00.000000000+00:00"
        );
        assert_eq!(rfc3339_of(-1), "1969-12-31T23:59:59.999999999+00:00");
        assert_eq!(
            rfc3339_of(4_102_444_799_999_999_999),
            "2099-12-31T23:59:59.999999999+00:00"
        );
    }

    #[test]
    fn now_reads_back_within_a_second_of_the_clock() {
        let before = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("after 1970")
                .as_nanos(),
        )
        .expect("fits");
        let read = unix_ns_of(&now_rfc3339()).expect("reads its own text");
        assert!(
            read >= before && read - before < 1_000_000_000,
            "{read} {before}"
        );
    }

    #[test]
    fn what_is_written_reads_back_for_every_kind_of_day() {
        let mut ns: i128 = -3_000_000_000_000_000_000;
        while ns < 9_000_000_000_000_000_000 {
            let text = rfc3339_of(ns);
            assert_eq!(i128::from(unix_ns_of(&text).expect(&text)), ns, "{text}");
            ns += 86_399_999_999_999;
        }
    }

    #[test]
    fn an_offset_a_z_a_short_fraction_and_a_space_are_read() {
        let base = unix_ns_of("2026-12-15T12:00:00.000000000+00:00").expect("base");
        assert_eq!(unix_ns_of("2026-12-15T12:00:00Z"), Some(base));
        assert_eq!(unix_ns_of("2026-12-15t12:00:00z"), Some(base));
        assert_eq!(unix_ns_of("2026-12-15 12:00:00+00:00"), Some(base));
        assert_eq!(unix_ns_of("2026-12-15T14:00:00+02:00"), Some(base));
        assert_eq!(unix_ns_of("2026-12-15T09:30:00-02:30"), Some(base));
        assert_eq!(
            unix_ns_of("2026-12-15T12:00:00.5Z"),
            Some(base + 500_000_000)
        );
        assert_eq!(
            unix_ns_of("2026-12-15T12:00:00.123456789999Z"),
            Some(base + 123_456_789)
        );
    }

    #[test]
    fn what_isn_t_a_timestamp_is_refused() {
        for text in [
            "",
            "2026-12-15",
            "2026-13-15T12:00:00Z",
            "2026-02-29T12:00:00Z",
            "2026-12-32T12:00:00Z",
            "2026-12-15T24:00:00Z",
            "2026-12-15T12:60:00Z",
            "2026-12-15T12:00:61Z",
            "2026-12-15T12:00:00",
            "2026-12-15T12:00:00.Z",
            "2026-12-15T12:00:00+0200",
            "2026-12-15T12:00:00+24:00",
            "2026-12-15T12:00:00Zjunk",
            "+026-12-15T12:00:00Z",
            "2026-12-15T12:00:00é",
            // Past the range of a signed 64-bit count of nanoseconds, 2262.
            "2300-01-01T00:00:00Z",
        ] {
            assert_eq!(unix_ns_of(text), None, "{text:?}");
        }
    }
}
