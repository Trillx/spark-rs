//! Quiet times: hours of the week in which nothing notifies, such as
//! weeknights from 6 PM to 7 AM. They're on the user's own clock.

use chrono::{DateTime, Datelike, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: u16 = 24 * 60;
/// How far to look for the end: past a week, it's always quiet.
const AHEAD_MINUTES: i64 = 8 * DAY_MINUTES as i64;

/// The same hours on some days of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietTime {
    /// The days it starts on, Sunday first.
    pub days: [bool; 7],
    /// Minutes after midnight. It ends the next day if `to` isn't later than
    /// `from`: from midnight to midnight is the whole day.
    pub from: u16,
    pub to: u16,
}

impl QuietTime {
    /// Whether it's a time there can be.
    pub fn is_valid(&self) -> bool {
        self.days.contains(&true) && self.from < DAY_MINUTES && self.to < DAY_MINUTES
    }

    /// Whether it has `minute` of `weekday` (0 is Sunday).
    fn has(&self, weekday: usize, minute: u16) -> bool {
        let today = self.days[weekday];
        if self.from < self.to {
            return today && (self.from..self.to).contains(&minute);
        }
        let yesterday = self.days[(weekday + 6) % 7];
        (today && minute >= self.from) || (yesterday && minute < self.to)
    }
}

/// Whether `now` (Unix ms) is in one of `times`, on the clock of `zone`.
pub fn is_quiet(times: &[QuietTime], now: i64, zone: &impl TimeZone) -> bool {
    let Some(now) = DateTime::<Utc>::from_timestamp_millis(now) else {
        return false;
    };
    let now = now.with_timezone(zone).naive_local();
    let weekday = now.weekday().num_days_from_sunday() as usize;
    let minute = (now.hour() * 60 + now.minute()) as u16;
    times.iter().any(|t| t.has(weekday, minute))
}

/// When it's no longer quiet, from `now` on: `now` itself if it isn't quiet,
/// and `None` if it always is.
pub fn quiet_until(times: &[QuietTime], now: i64, zone: &impl TimeZone) -> Option<i64> {
    if !is_quiet(times, now, zone) {
        return Some(now);
    }
    let minute = now - now.rem_euclid(MINUTE_MS);
    (1..=AHEAD_MINUTES)
        .map(|n| minute + n * MINUTE_MS)
        .find(|&at| !is_quiet(times, at, zone))
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;

    use super::*;

    const HOUR: i64 = 60 * MINUTE_MS;
    const DAY: i64 = 24 * HOUR;
    /// 2026-10-28T00:00:00Z, a Wednesday.
    const WEDNESDAY: i64 = 1_793_145_600_000;
    const WEEKDAYS: [bool; 7] = [false, true, true, true, true, true, false];

    #[test]
    fn a_night_belongs_to_the_day_it_starts_on() {
        let nights = [QuietTime {
            days: WEEKDAYS,
            from: 18 * 60,
            to: 7 * 60,
        }];
        let quiet = |at| is_quiet(&nights, at, &Utc);
        assert!(!quiet(WEDNESDAY + 18 * HOUR - 1));
        assert!(quiet(WEDNESDAY + 18 * HOUR));
        assert!(quiet(WEDNESDAY + DAY + 7 * HOUR - 1));
        assert!(!quiet(WEDNESDAY + DAY + 7 * HOUR));
        // Friday's lasts into Saturday, which has none, nor has Sunday.
        let saturday = WEDNESDAY + 3 * DAY;
        assert!(quiet(saturday + 6 * HOUR));
        assert!(!quiet(saturday + 20 * HOUR));
        assert!(!quiet(saturday + 2 * DAY + 6 * HOUR));
    }

    #[test]
    fn hours_within_a_day_and_whole_days() {
        let lunch = QuietTime {
            days: WEEKDAYS,
            from: 12 * 60,
            to: 13 * 60,
        };
        assert!(is_quiet(&[lunch], WEDNESDAY + 12 * HOUR, &Utc));
        assert!(!is_quiet(&[lunch], WEDNESDAY + 13 * HOUR, &Utc));
        assert!(!is_quiet(&[lunch], WEDNESDAY + 2 * HOUR, &Utc));
        let mut wednesdays = QuietTime {
            days: [false; 7],
            from: 0,
            to: 0,
        };
        assert!(!wednesdays.is_valid(), "on no day");
        wednesdays.days[3] = true;
        assert!(wednesdays.is_valid());
        assert!(!is_quiet(&[wednesdays], WEDNESDAY - 1, &Utc));
        assert!(is_quiet(&[wednesdays], WEDNESDAY, &Utc));
        assert!(is_quiet(&[wednesdays], WEDNESDAY + DAY - 1, &Utc));
        assert!(!is_quiet(&[wednesdays], WEDNESDAY + DAY, &Utc));
    }

    #[test]
    fn it_ends_on_the_users_clock_where_no_other_goes_on() {
        let nights = QuietTime {
            days: WEEKDAYS,
            from: 18 * 60,
            to: 7 * 60,
        };
        let weekend = QuietTime {
            days: [true, false, false, false, false, false, true],
            from: 0,
            to: 0,
        };
        let chicago = FixedOffset::west_opt(5 * 3600).unwrap();
        let midnight = WEDNESDAY + 5 * HOUR;
        let until = |times: &[QuietTime], at| quiet_until(times, at, &chicago);
        let noon = midnight + 12 * HOUR;
        assert_eq!(until(&[nights, weekend], noon), Some(noon), "not quiet");
        assert_eq!(
            until(&[nights, weekend], midnight + 20 * HOUR + 1_234),
            Some(midnight + DAY + 7 * HOUR)
        );
        // Friday's night, then the weekend to Monday.
        assert_eq!(
            until(&[nights, weekend], midnight + 2 * DAY + 19 * HOUR),
            Some(midnight + 5 * DAY)
        );
        let always = QuietTime {
            days: [true; 7],
            from: 0,
            to: 0,
        };
        assert_eq!(until(&[always], noon), None);
    }
}
