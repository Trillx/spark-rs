//! When the devices are left in peace: quiet times that come back every
//! week, and a pause that ends by itself. What would have notified meanwhile
//! waits, and is told of together once it's over (`Server::tell_held`).

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use spark_alerts::quiet::{QuietTime, is_quiet, quiet_until};
use spark_assistant::clock::Tz;
use spark_store::{Message, MessageState};

use crate::files::JsonFile;
use crate::push::Note;
use crate::sync::short_note;

/// More quiet times than anyone needs.
const MOST_TIMES: usize = 20;
/// What waited, in the notification that tells of it: more are a number.
const SUMMED_UP: usize = 4;

/// What the user set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Quiet {
    pub times: Vec<QuietTime>,
    /// Alerts before events come anyway: a meeting doesn't wait.
    pub events: bool,
}

impl Default for Quiet {
    fn default() -> Self {
        Self {
            times: Vec::new(),
            events: true,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    #[serde(flatten)]
    quiet: Quiet,
    /// When the pause is over (Unix ms).
    paused: Option<i64>,
}

/// How it is now, for the app.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    #[serde(flatten)]
    quiet: Quiet,
    /// When the pause is over, while there's one.
    paused: Option<i64>,
    /// It's quiet now, by the pause or a quiet time.
    now: bool,
    /// Until when. Not there if it always is.
    until: Option<i64>,
}

pub struct QuietTimes(JsonFile);

impl QuietTimes {
    pub fn open(data: &Path) -> Self {
        Self(JsonFile::new(data.join("quiet.json")))
    }

    /// False, with nothing changed, if there can't be such times.
    pub fn set(&self, new: Quiet) -> Result<bool> {
        if new.times.len() > MOST_TIMES || !new.times.iter().all(QuietTime::is_valid) {
            return Ok(false);
        }
        self.0.update(|saved: &mut Saved| saved.quiet = new)?;
        Ok(true)
    }

    /// Pauses notifications until then, or ends the pause.
    pub fn pause(&self, until: Option<i64>) -> Result<()> {
        self.0.update(|saved: &mut Saved| saved.paused = until)
    }

    /// The quiet times are on the clock of `zone`, the phone's. Without it,
    /// only a pause counts.
    pub fn is_quiet(&self, now: i64, zone: Option<Tz>) -> Result<bool> {
        let Saved { quiet, paused } = self.0.read()?;
        Ok(paused.is_some_and(|until| now < until)
            || zone.is_some_and(|zone| is_quiet(&quiet.times, now, &zone)))
    }

    /// Whether alerts before events are held back now.
    pub fn mutes_events(&self, now: i64, zone: Option<Tz>) -> Result<bool> {
        let events = self.0.read::<Saved>()?.quiet.events;
        Ok(!events && self.is_quiet(now, zone)?)
    }

    pub fn state(&self, now: i64, zone: Option<Tz>) -> Result<State> {
        let Saved { quiet, paused } = self.0.read()?;
        let paused = paused.filter(|&until| now < until);
        // A pause may end in a quiet time.
        let from = paused.unwrap_or(now);
        let until = match zone {
            Some(zone) => quiet_until(&quiet.times, from, &zone),
            None => Some(from),
        };
        Ok(State {
            now: until != Some(now),
            until: until.filter(|&until| until != now),
            quiet,
            paused,
        })
    }
}

/// Whether a notification about `message` is still worth it: not once the
/// user read it or put it away, on this phone or elsewhere.
pub fn still_waits(message: &Message) -> bool {
    let away = !matches!(message.state, MessageState::Inbox | MessageState::Filed);
    message.reminder.is_some() || (message.unread && !away)
}

/// One notification for what waited, newest first.
pub fn sum_up(mut held: Vec<Note>) -> Option<Note> {
    if held.len() < 2 {
        return held.pop();
    }
    let mut lines: Vec<String> = held
        .iter()
        .take(SUMMED_UP)
        .map(|note| match note.body.lines().next() {
            Some(first) => format!("{}: {first}", note.title),
            None => note.title.clone(),
        })
        .collect();
    if held.len() > SUMMED_UP {
        lines.push(format!("and {} more", held.len() - SUMMED_UP));
    }
    let title = format!("{} notifications while it was quiet", held.len());
    Some(short_note(&title, &lines.join("\n"), "quiet".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::TestDir;

    const HOUR: i64 = 60 * 60_000;
    /// 2026-10-28T00:00:00Z, a Wednesday.
    const WEDNESDAY: i64 = 1_793_145_600_000;

    fn nights() -> Quiet {
        Quiet {
            times: vec![QuietTime {
                days: [true; 7],
                from: 22 * 60,
                to: 7 * 60,
            }],
            events: false,
        }
    }

    #[test]
    fn a_pause_ends_by_itself_and_a_quiet_time_goes_on() {
        let dir = TestDir::new("quiet");
        let quiet = QuietTimes::open(&dir.0);
        let utc = Some(Tz::UTC);
        let evening = WEDNESDAY + 20 * HOUR;
        let state = quiet.state(evening, utc).unwrap();
        assert!(!state.now && state.until.is_none() && state.quiet.events);

        quiet.pause(Some(evening + HOUR)).unwrap();
        assert!(quiet.is_quiet(evening, None).unwrap());
        assert!(!quiet.mutes_events(evening, utc).unwrap());
        assert!(!quiet.is_quiet(evening + HOUR, None).unwrap());
        let state = quiet.state(evening, utc).unwrap();
        assert_eq!((state.now, state.until), (true, Some(evening + HOUR)));

        // Paused into the night, it's quiet until the morning.
        assert!(quiet.set(nights()).unwrap());
        quiet.pause(Some(evening + 3 * HOUR)).unwrap();
        let state = quiet.state(evening, utc).unwrap();
        assert_eq!(state.paused, Some(evening + 3 * HOUR), "it's still paused");
        assert_eq!(state.until, Some(WEDNESDAY + 31 * HOUR));
        quiet.pause(None).unwrap();
        assert!(!quiet.is_quiet(evening, utc).unwrap());
        assert!(quiet.mutes_events(evening + 3 * HOUR, utc).unwrap());
        let night = evening + 3 * HOUR;
        assert!(!quiet.is_quiet(night, None).unwrap(), "no clock yet");

        let mut wrong = nights();
        wrong.times[0].to = 24 * 60;
        assert!(!quiet.set(wrong).unwrap());
        assert_eq!(quiet.state(evening, utc).unwrap().quiet, nights());
    }

    #[test]
    fn what_waited_is_told_of_together() {
        let note =
            |n: usize| short_note(&format!("Ana {n}"), "Lunch?\nAt noon", format!("mail-{n}"));
        assert_eq!(sum_up(Vec::new()), None);
        assert_eq!(sum_up(vec![note(1)]), Some(note(1)), "one, as it was");
        let two = sum_up(vec![note(2), note(1)]).unwrap();
        assert_eq!(two.title, "2 notifications while it was quiet");
        assert_eq!(two.body, "Ana 2: Lunch?\nAna 1: Lunch?");
        let many = sum_up((0..6).map(note).collect()).unwrap();
        assert!(many.body.ends_with("Ana 3: Lunch?\nand 2 more"));
    }
}
