//! Lengths of time given on a command line, or read from a script or a
//! recording, held to what a `Duration` and the clocks can take.
//!
//! `Duration::from_secs_f64` panics on a number it can't hold (1e300, or
//! anything past about 1.8e19), and `Duration::div_f64` on a quotient that
//! overflows, so a command given a huge number died with exit 101 and a Rust
//! panic, which isn't one of the documented exit codes. A length is refused
//! past a year instead, which no command here has a use for waiting out.

use std::time::Duration;

/// The longest length of time a command takes: A year.
pub(crate) const MAX_SECONDS: f64 = 365.25 * 24.0 * 3600.0;

/// The slowest and the fastest a recording or a replay is played at. At
/// the slowest, a length of up to [`MAX_SECONDS`] stretches to 3e13 seconds,
/// and a recording's longest span, 584 years of nanoseconds, to 2e16, both
/// inside what a `Duration` holds.
pub(crate) const MIN_SPEED: f64 = 1e-6;
pub(crate) const MAX_SPEED: f64 = 1e6;

/// A number of seconds as a `Duration`, or `None` when it's negative, not a
/// number, or longer than [`MAX_SECONDS`].
pub(crate) fn from_seconds(seconds: f64) -> Option<Duration> {
    if !(0.0..=MAX_SECONDS).contains(&seconds) {
        return None;
    }
    Duration::try_from_secs_f64(seconds).ok()
}

/// `length` at `speed` times the pace, or `None` when `speed` is outside
/// [`MIN_SPEED`] and [`MAX_SPEED`].
pub(crate) fn at_speed(length: Duration, speed: f64) -> Option<Duration> {
    if !(MIN_SPEED..=MAX_SPEED).contains(&speed) {
        return None;
    }
    Duration::try_from_secs_f64(length.as_secs_f64() / speed).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_past_a_year_or_not_a_number_is_refused() {
        assert_eq!(from_seconds(1.5), Some(Duration::from_millis(1500)));
        assert_eq!(from_seconds(0.0), Some(Duration::ZERO));
        assert!(from_seconds(1e300).is_none());
        assert!(from_seconds(f64::INFINITY).is_none());
        assert!(from_seconds(f64::NAN).is_none());
        assert!(from_seconds(-1.0).is_none());
        assert!(from_seconds(MAX_SECONDS * 2.0).is_none());
        assert!(from_seconds(MAX_SECONDS).is_some());
    }

    #[test]
    fn a_speed_outside_the_range_is_refused_and_inside_it_never_overflows() {
        assert_eq!(
            at_speed(Duration::from_secs(10), 4.0),
            Some(Duration::from_millis(2500))
        );
        assert!(at_speed(Duration::from_secs(1), 1e-30).is_none());
        assert!(at_speed(Duration::from_secs(1), 0.0).is_none());
        assert!(at_speed(Duration::from_secs(1), f64::NAN).is_none());
        // The longest span a recording holds, at the slowest speed.
        let longest = Duration::from_nanos(u64::MAX);
        assert!(at_speed(longest, MIN_SPEED).is_some());
    }
}
