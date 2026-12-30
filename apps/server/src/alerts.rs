//! Alerts before events, on the phones: at each event's alert time, on the
//! phone's clock, as the server's own may be in another time zone. The
//! desktop app shows its own (its `alerts.rs`), snoozed there alone.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use spark_alerts::events::{self, Clock, Due, GRACE_MS};
use spark_assistant::clock::Tz;
use spark_store::Store;

use crate::files::JsonFile;
use crate::push::Note;
use crate::sync::short_note;

/// The clock of the phone that opened the app last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneClock {
    /// Its time zone, by its IANA name.
    zone: String,
    /// Whether it says "2:00 PM" and not "14:00".
    hour12: bool,
}

impl PhoneClock {
    fn clock(&self) -> Clock<Tz> {
        Clock {
            // UTC says the same moments, if it's not known.
            zone: self.zone.parse().unwrap_or(Tz::UTC),
            time: match self.hour12 {
                true => |t| t.format("%-I:%M %p").to_string(),
                false => |t| t.format("%H:%M").to_string(),
            },
            date: |d, year| {
                let shape = if year { "%a, %b %-d, %Y" } else { "%a, %b %-d" };
                d.format(shape).to_string()
            },
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    clock: Option<PhoneClock>,
    /// The alerts that went out, by `Due::key`, until their events end.
    told: BTreeMap<String, i64>,
}

pub struct EventAlerts(JsonFile);

impl EventAlerts {
    pub fn open(data: &Path) -> Self {
        Self(JsonFile::new(data.join("event-alerts.json")))
    }

    pub fn clock(&self) -> Result<Option<PhoneClock>> {
        Ok(self.0.read::<Saved>()?.clock)
    }

    pub fn set_clock(&self, clock: PhoneClock) -> Result<()> {
        self.0.update(|saved: &mut Saved| saved.clock = Some(clock))
    }

    /// The phone's time zone, once one said what it is.
    pub fn zone(&self) -> Result<Option<Tz>> {
        Ok(self.clock()?.map(|clock| clock.clock().zone))
    }

    /// The alerts due at `now`, each once. None before a phone said what its
    /// clock is.
    pub fn due(&self, store: &Store, now: i64) -> Result<Vec<Note>> {
        let Saved { clock, told } = self.0.read()?;
        let Some(clock) = clock.map(|clock| clock.clock()) else {
            return Ok(Vec::new());
        };
        let mut due = events::coming(store, now, &clock.zone)?;
        due.retain(|d| events::on_time(d.at, now) && !told.contains_key(&d.key));
        if due.is_empty() {
            return Ok(Vec::new());
        }
        self.0.update(|saved: &mut Saved| {
            saved.told.retain(|_, end| *end > now);
            let new = due.iter().map(|d| (d.key.clone(), d.event.end));
            saved.told.extend(new);
        })?;
        Ok(due.iter().map(|d| note(d, &clock)).collect())
    }
}

fn note(due: &Due, clock: &Clock<Tz>) -> Note {
    let e = &due.event;
    let mut text = events::starts(e, due.at, clock);
    let place = e.location.as_deref().unwrap_or_default().trim();
    // The event has a call's link, to tap.
    if !place.is_empty() && !place.contains("://") {
        text = format!("{text}\n{place}");
    }
    let note = short_note(&events::title(e), &text, format!("event-{}", due.id));
    Note {
        // "Starts in 10 minutes" is no use on a phone turned on after it did.
        until: Some(e.start.max(due.at + GRACE_MS)),
        ..note
    }
}

#[cfg(test)]
mod tests {
    use spark_mail::calendar::Event;
    use spark_store::{AccountKind, NewAccount, RemoteCalendar, RemoteEvent};

    use super::*;
    use crate::files::TestDir;

    const MIN: i64 = 60_000;
    /// 2026-10-28T19:00:00Z, 2 PM in Chicago.
    const TWO: i64 = 1_793_181_600_000 + 9 * 60 * MIN;

    #[test]
    fn an_event_alerts_once_on_the_phones_clock() {
        let dir = TestDir::new("event-alerts");
        let alerts = EventAlerts::open(&dir.0);
        let mut store = Store::open_in_memory().unwrap();
        let new = NewAccount {
            kind: AccountKind::Microsoft,
            email: "me@example.com",
            name: "Me",
            label: "Work",
            config: "{}",
        };
        let account = store.add_account(&new).unwrap();
        let listed = [RemoteCalendar {
            remote_id: "c".into(),
            name: "Calendar".into(),
            color: None,
            is_default: true,
            own: true,
        }];
        store.replace_calendars(account.id, &listed).unwrap();
        let calendar = store.calendars().unwrap()[0].id;
        let put = |store: &mut Store, start: i64, place: &str| {
            let event = Event {
                title: "Review".into(),
                start,
                end: start + 30 * MIN,
                location: Some(place.into()),
                reminder: Some(15),
                ..Default::default()
            };
            let event = RemoteEvent {
                remote_id: "e".into(),
                start,
                end: event.end,
                data: event.to_json(),
            };
            store
                .replace_events(calendar, 0, i64::MAX, &[event])
                .unwrap();
        };
        put(&mut store, TWO, "Room 2");
        let at = TWO - 15 * MIN;
        assert!(alerts.due(&store, at).unwrap().is_empty(), "no clock yet");

        let clock = |hour12| PhoneClock {
            zone: "America/Chicago".into(),
            hour12,
        };
        alerts.set_clock(clock(true)).unwrap();
        assert!(alerts.due(&store, at - 1).unwrap().is_empty(), "too early");
        let due = alerts.due(&store, at + 3_000).unwrap();
        let id = store.events_between(0, i64::MAX).unwrap()[0].id;
        let first = Note {
            title: "📅 Review".into(),
            body: "Starts in 15 minutes at 2:00 PM\nRoom 2".into(),
            tag: format!("event-{id}"),
            badge: None,
            until: Some(TWO),
        };
        assert_eq!(due, [first]);
        assert!(alerts.due(&store, at + 8_000).unwrap().is_empty(), "once");

        // Moved, it alerts again.
        put(&mut store, TWO + 60 * MIN, "https://teams.example.com/l/1");
        alerts.set_clock(clock(false)).unwrap();
        let due = alerts.due(&store, at + 60 * MIN).unwrap();
        assert_eq!(due[0].body, "Starts in 15 minutes at 15:00");
        assert_eq!(alerts.clock().unwrap(), Some(clock(false)));
    }
}
