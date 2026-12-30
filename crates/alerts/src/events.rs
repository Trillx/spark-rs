//! Alerts before events, at the alert time Outlook or Google keeps for each
//! in the user's own calendars: which are due, and what they say ("Starts in
//! 15 minutes at 10:00 AM"), worded as Spark words it. Like Spark, one missed
//! while the computer was off isn't shown late.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};
use spark_mail::calendar::{Event, Response};
use spark_store::{Result, Store};

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// Outlook's longest reminder is two weeks; a day more covers all-day
/// events, whose reminders count from the midnight before.
const AHEAD_MS: i64 = 15 * DAY_MS;
/// An alert shows this long after its time at most: on time, give or take
/// the timer and a slow first read of the calendars, not after a night off.
pub const GRACE_MS: i64 = 2 * MINUTE_MS;
/// Alerts further ahead than this say the day and time, not how long.
const SAY_DAY_MS: i64 = 6 * 60 * MINUTE_MS;

/// The user's clock, and how they write its times and dates.
pub struct Clock<Z> {
    pub zone: Z,
    /// "10:00 AM" or "10:00".
    pub time: fn(&NaiveDateTime) -> String,
    /// "Wed, Oct 28", with ", 2027" if the flag is set.
    pub date: fn(&NaiveDate, bool) -> String,
}

/// An event's alert, due at `at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// The event's calendar, id there and start: a moved event alerts again.
    pub key: String,
    pub at: i64,
    /// The stored event's.
    pub id: i64,
    pub event: Event,
}

/// The stretch to keep up to date from the calendars' servers, for alerts
/// set far ahead to come on time: [start, end) in Unix ms.
pub fn span(now: i64) -> (i64, i64) {
    (now - DAY_MS, now + AHEAD_MS)
}

/// The alerts of the stored events in the user's own calendars, of every
/// account, that haven't ended, earliest first. Calendars others share with
/// them don't alert.
pub fn coming(store: &Store, now: i64, zone: &impl TimeZone) -> Result<Vec<Due>> {
    let calendars = store.calendars()?;
    let (start, end) = span(now);
    let mut coming: Vec<Due> = store
        .events_between(start, end)?
        .into_iter()
        .filter(|e| calendars.iter().any(|c| c.id == e.calendar_id && c.own))
        .filter_map(|stored| {
            let event = Event::from_json(&stored.data);
            let at = alert_time(&event, zone)?;
            wanted(&event, now).then(|| Due {
                key: format!(
                    "{}/{}/{}",
                    stored.calendar_id, stored.remote_id, event.start
                ),
                at,
                id: stored.id,
                event,
            })
        })
        .collect();
    coming.sort_by_key(|d| d.at);
    Ok(coming)
}

/// Whether an alert at `at` shows at `now`: on time, not late.
pub fn on_time(at: i64, now: i64) -> bool {
    at <= now && now < at + GRACE_MS
}

/// When `e`'s alert goes off (Unix ms), if it has one. An all-day event's
/// counts back from the midnight its day starts on the user's clock.
fn alert_time(e: &Event, zone: &impl TimeZone) -> Option<i64> {
    let before = e.reminder? * MINUTE_MS;
    let start = if e.all_day {
        local_midnight(utc_date(e.start)?, zone)?
    } else {
        e.start
    };
    Some(start - before)
}

/// Whether `e` alerts at all: not declined, canceled or over.
fn wanted(e: &Event, now: i64) -> bool {
    !e.canceled && e.response != Response::Declined && now < e.end
}

/// The calendar date an all-day event's UTC-midnight time stands for.
fn utc_date(ms: i64) -> Option<NaiveDate> {
    DateTime::<Utc>::from_timestamp_millis(ms).map(|t| t.date_naive())
}

/// The start of `date` on the clock of `zone` (Unix ms).
fn local_midnight(date: NaiveDate, zone: &impl TimeZone) -> Option<i64> {
    let midnight = date.and_hms_opt(0, 0, 0)?;
    zone.from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.timestamp_millis())
}

/// Spark's 📅 and the event's title.
pub fn title(e: &Event) -> String {
    let title = e.title.trim();
    format!("📅 {}", if title.is_empty() { "No Title" } else { title })
}

/// What the alert says under the event's title at `when`, as Spark words it.
pub fn starts(e: &Event, when: i64, clock: &Clock<impl TimeZone>) -> String {
    let local = |ms: i64| {
        DateTime::<Utc>::from_timestamp_millis(ms)
            .map(|t| t.with_timezone(&clock.zone).naive_local())
    };
    let Some(now) = local(when) else {
        return String::new();
    };
    // The year only when it isn't this one.
    let date = |d: NaiveDate| (clock.date)(&d, d.year() != now.year());
    if e.all_day {
        let Some(day) = utc_date(e.start) else {
            return String::new();
        };
        return match (day - now.date()).num_days() {
            ..=0 => "Starts today".into(),
            1 => "Starts tomorrow".into(),
            _ => format!("Starts on {}", date(day)),
        };
    }
    let left = e.start - when;
    if left < MINUTE_MS {
        return "Starts now".into();
    }
    let Some(start) = local(e.start) else {
        return String::new();
    };
    let at = (clock.time)(&start);
    if left <= SAY_DAY_MS {
        return format!("Starts in {} at {at}", duration(left));
    }
    match (start.date() - now.date()).num_days() {
        0 => format!("Starts Today at {at}"),
        1 => format!("Starts Tomorrow at {at}"),
        _ => format!("Starts on {} at {at}", date(start.date())),
    }
}

/// "15 minutes", "1 hour", "2 hours 5 minutes"; seconds are dropped.
fn duration(ms: i64) -> String {
    let minutes = ms / MINUTE_MS;
    let (h, m) = (minutes / 60, minutes % 60);
    let plural = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match (h, m) {
        (0, m) => plural(m, "minute"),
        (h, 0) => plural(h, "hour"),
        (h, m) => format!("{} {}", plural(h, "hour"), plural(m, "minute")),
    }
}

#[cfg(test)]
mod tests {
    use chrono::FixedOffset;
    use spark_store::{AccountKind, NewAccount, RemoteCalendar, RemoteEvent};

    use super::*;

    const MIN: i64 = MINUTE_MS;
    const HOUR: i64 = 60 * MIN;
    /// 2026-10-28T10:00:00Z, a Wednesday.
    const TEN: i64 = 1_793_181_600_000;
    /// Its day, all day.
    const MIDNIGHT: i64 = TEN - 10 * HOUR;

    fn clock<Z>(zone: Z) -> Clock<Z> {
        Clock {
            zone,
            time: |t| t.format("%H:%M").to_string(),
            date: |d, year| {
                let shape = if year { "%a, %b %-d, %Y" } else { "%a, %b %-d" };
                d.format(shape).to_string()
            },
        }
    }

    fn standup() -> Event {
        Event {
            title: "Standup".into(),
            start: TEN,
            end: TEN + 15 * MIN,
            response: Response::Accepted,
            reminder: Some(15),
            ..Default::default()
        }
    }

    fn offsite() -> Event {
        Event {
            title: "Offsite".into(),
            all_day: true,
            start: MIDNIGHT,
            end: MIDNIGHT + DAY_MS,
            reminder: Some(18 * 60),
            ..standup()
        }
    }

    #[test]
    fn alerts_go_off_the_reminder_before_the_start() {
        assert_eq!(alert_time(&standup(), &Utc), Some(TEN - 15 * MIN));
        let at_start = Event {
            reminder: Some(0),
            ..standup()
        };
        assert_eq!(alert_time(&at_start, &Utc), Some(TEN));
        let none = Event {
            reminder: None,
            ..standup()
        };
        assert_eq!(alert_time(&none, &Utc), None);
    }

    #[test]
    fn all_day_alerts_count_from_midnight_on_the_users_clock() {
        // Outlook's 18 hours: 6 AM the day before.
        let six_am = MIDNIGHT - 18 * HOUR;
        assert_eq!(alert_time(&offsite(), &Utc), Some(six_am));
        let pacific = FixedOffset::west_opt(7 * 3600).unwrap();
        assert_eq!(alert_time(&offsite(), &pacific), Some(six_am + 7 * HOUR));
    }

    #[test]
    fn alerts_come_on_time_and_never_late() {
        let at = TEN - 15 * MIN;
        assert!(!on_time(at, at - 1));
        assert!(on_time(at, at));
        assert!(on_time(at, at + MIN), "the timer, a slow first refresh");
        // Missed while the app was closed or the computer asleep: dropped, as in Spark.
        assert!(!on_time(at, at + GRACE_MS));
        assert!(!on_time(at, TEN - 2 * MIN));
    }

    #[test]
    fn declined_canceled_and_ended_events_dont_alert() {
        assert!(wanted(&standup(), TEN));
        let declined = Event {
            response: Response::Declined,
            ..standup()
        };
        let canceled = Event {
            canceled: true,
            ..standup()
        };
        assert!(!wanted(&declined, TEN - 15 * MIN));
        assert!(!wanted(&canceled, TEN - 15 * MIN));
        assert!(!wanted(&standup(), TEN + 15 * MIN));
    }

    #[test]
    fn timed_alerts_say_how_long_up_to_six_hours_then_the_day() {
        let e = standup();
        let says = |when: i64| starts(&e, when, &clock(Utc));
        assert_eq!(says(TEN - 15 * MIN), "Starts in 15 minutes at 10:00");
        // Seconds are dropped, not rounded up.
        assert_eq!(
            says(TEN - 15 * MIN + 1_000),
            "Starts in 14 minutes at 10:00"
        );
        assert_eq!(says(TEN - 90 * MIN), "Starts in 1 hour 30 minutes at 10:00");
        assert_eq!(says(TEN - 6 * HOUR), "Starts in 6 hours at 10:00");
        assert_eq!(says(TEN - 30_000), "Starts now");
        assert_eq!(says(TEN + 3 * MIN), "Starts now", "a snooze past the start");
        let early = Event {
            start: TEN + 10 * HOUR,
            end: TEN + 11 * HOUR,
            ..standup()
        };
        assert_eq!(
            starts(&early, TEN - 3 * HOUR, &clock(Utc)),
            "Starts Today at 20:00"
        );
        assert_eq!(
            starts(&e, TEN - DAY_MS, &clock(Utc)),
            "Starts Tomorrow at 10:00"
        );
        assert_eq!(
            starts(&e, TEN - 7 * DAY_MS, &clock(Utc)),
            "Starts on Wed, Oct 28 at 10:00"
        );
        let next_year = Event {
            start: TEN + 70 * DAY_MS,
            end: TEN + 70 * DAY_MS + HOUR,
            ..standup()
        };
        assert_eq!(
            starts(&next_year, TEN, &clock(Utc)),
            "Starts on Wed, Jan 6, 2027 at 10:00"
        );
    }

    #[test]
    fn all_day_alerts_say_the_day() {
        let e = offsite();
        assert_eq!(starts(&e, MIDNIGHT + 9 * HOUR, &clock(Utc)), "Starts today");
        assert_eq!(
            starts(&e, MIDNIGHT - 18 * HOUR, &clock(Utc)),
            "Starts tomorrow"
        );
        assert_eq!(
            starts(&e, MIDNIGHT - 7 * DAY_MS, &clock(Utc)),
            "Starts on Wed, Oct 28"
        );
        // The day is the user's: 6 PM the evening before in UTC−7 is still the day before.
        let pacific = FixedOffset::west_opt(7 * 3600).unwrap();
        assert_eq!(
            starts(&e, MIDNIGHT + HOUR, &clock(pacific)),
            "Starts tomorrow"
        );
    }

    #[test]
    fn events_in_the_users_own_calendars_alert() {
        let mut store = Store::open_in_memory().unwrap();
        let new = NewAccount {
            kind: AccountKind::Microsoft,
            email: "me@example.com",
            name: "Me",
            label: "Work",
            config: "{}",
        };
        let account = store.add_account(&new).unwrap();
        let calendar = |name: &str, own: bool| RemoteCalendar {
            remote_id: name.into(),
            name: name.into(),
            color: None,
            is_default: own,
            own,
        };
        let listed = [calendar("Mine", true), calendar("Lee's", false)];
        store.replace_calendars(account.id, &listed).unwrap();
        let event = |id: &str, event: Event| RemoteEvent {
            remote_id: id.into(),
            start: event.start,
            end: event.end,
            data: event.to_json(),
        };
        let quiet = Event {
            reminder: None,
            ..standup()
        };
        let events = [
            event("standup", standup()),
            event("offsite", offsite()),
            event("quiet", quiet),
        ];
        let now = MIDNIGHT - 20 * HOUR;
        let (start, end) = span(now);
        for calendar in store.calendars().unwrap() {
            store
                .replace_events(calendar.id, start, end, &events)
                .unwrap();
        }
        let due = coming(&store, now, &Utc).unwrap();
        let own = store.calendars().unwrap()[0].id;
        assert_eq!(due.len(), 2, "not Lee's, nor one without an alert");
        assert_eq!(title(&due[0].event), "📅 Offsite");
        assert_eq!(due[0].at, MIDNIGHT - 18 * HOUR);
        assert_eq!(due[1].at, TEN - 15 * MIN);
        assert_eq!(due[1].key, format!("{own}/standup/{TEN}"));
        assert_eq!(title(&Event::default()), "📅 No Title");
    }
}
