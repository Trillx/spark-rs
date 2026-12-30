//! Google Calendar, for Gmail accounts signed in with Google: the user's
//! calendars, their events over a stretch of time, answering invitations,
//! and making, changing and deleting the user's own events.
//!
//! Changes to events are worked out once, for Microsoft 365, in Graph's
//! shapes (`calendar::changed_event_body`, `calendar::series_from`,
//! `recurrence`). This reads an event as Graph would give it (`as_graph`)
//! and writes a change made in Graph's shape as Google takes it
//! (`from_graph`), a repeat rule as the RRULE it is there. What Graph has no
//! word for goes along under `google`, so a series split in two keeps it.
//!
//! Time zones go by IANA's names here, where Graph takes Windows'.

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use reqwest::{Method, StatusCode};
use serde_json::{Map, Value, json};
use spark_store::{RemoteCalendar, RemoteEvent};

use crate::calendar::{Event, EventDetails, Response, ShowAs, utc_wall};
use crate::graph::{iso_date, parse_iso_date, path};
use crate::invite::{Answer, Person, meeting_url, without_boilerplate};
use crate::parse::html_to_text;
use crate::recurrence::{add_days, weekday};
use crate::{Error, Result};

const HOST: &str = "www.googleapis.com";
pub(crate) const BASE: &str = "https://www.googleapis.com/calendar/v3";
const DAY_MS: i64 = 86_400_000;
/// Google's biggest page of events.
const EVENT_PAGE: &str = "2500";
/// How often a request Google turned away for coming too fast is tried again.
const RETRIES: u32 = 3;

/// What a new series made from an old one keeps of it, besides what Graph's
/// shape says.
const KEPT: &[&str] = &[
    "colorId",
    "reminders",
    "transparency",
    "visibility",
    "guestsCanInviteOthers",
    "guestsCanModify",
    "guestsCanSeeOtherGuests",
    "attachments",
    "extendedProperties",
    "source",
];

/// The calendar service, signed in, for one of its calendars where events
/// are read or changed (`calendar`, its id).
pub struct GoogleCalendar {
    base: String,
    token: String,
    calendar: String,
}

impl GoogleCalendar {
    pub fn new(base: &str, token: &str, calendar: &str) -> Self {
        Self {
            base: base.to_owned(),
            token: token.to_owned(),
            calendar: calendar.to_owned(),
        }
    }

    /// The same, for calendar `calendar`.
    pub fn of(&self, calendar: &str) -> Self {
        Self::new(&self.base, &self.token, calendar)
    }

    /// `url` under the service's base, with `query`.
    fn url(&self, url: &str, query: &[(&str, &str)]) -> String {
        let mut url = url::Url::parse(&format!("{}{url}", self.base)).expect("the URL is valid");
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url.into()
    }

    fn event_url(&self, calendar: &str, id: &str, query: &[(&str, &str)]) -> String {
        let url = format!("/calendars/{}/events/{}", segment(calendar), segment(id));
        self.url(&url, query)
    }

    /// Google's answer. A request it turned away for coming too fast is sent
    /// again after a moment, a few times.
    async fn send(&self, method: Method, url: &str, body: Option<&Value>) -> Result<Value> {
        let network = |e: reqwest::Error| Error::network(HOST, e);
        let mut tries = 0;
        loop {
            let mut request = crate::graph::http()
                .request(method.clone(), url)
                .bearer_auth(&self.token);
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request.send().await.map_err(network)?;
            let status = response.status();
            let text = response.text().await.map_err(network)?;
            if status.is_success() {
                // A deletion's answer is empty.
                return if text.trim().is_empty() {
                    Ok(Value::Null)
                } else {
                    serde_json::from_str(&text).map_err(|e| {
                        Error::Server(format!("Google Calendar sent an unexpected reply: {e}"))
                    })
                };
            }
            let said: Value = serde_json::from_str(&text).unwrap_or_default();
            if !too_fast(status, &said) {
                return Err(refused(status, &said));
            }
            if tries == RETRIES {
                return Err(Error::network(HOST, "Google is busy; trying again shortly"));
            }
            tokio::time::sleep(Duration::from_secs(1 << tries)).await;
            tries += 1;
        }
    }

    /// Every page of a listing, `each` told of one at a time.
    async fn pages(
        &self,
        url: &str,
        query: &[(&str, &str)],
        mut each: impl FnMut(&Value),
    ) -> Result<()> {
        let mut next: Option<String> = None;
        loop {
            let mut query = query.to_vec();
            if let Some(token) = &next {
                query.push(("pageToken", token));
            }
            let page = self.send(Method::GET, &self.url(url, &query), None).await?;
            each(&page);
            next = page["nextPageToken"].as_str().map(str::to_owned);
            if next.is_none() {
                return Ok(());
            }
        }
    }

    /// The user's calendars, their main one first, then their own.
    pub async fn calendars(&self) -> Result<Vec<RemoteCalendar>> {
        let mut calendars = Vec::new();
        self.pages("/users/me/calendarList", &[("maxResults", "250")], |page| {
            calendars.extend(items(page).iter().filter_map(to_calendar))
        })
        .await?;
        calendars.sort_by_key(|c| (!c.is_default, !c.own));
        Ok(calendars)
    }

    /// The calendar's events overlapping [start, end) (Unix ms), each
    /// occurrence of a repeating one on its own.
    pub async fn events(&self, start: i64, end: i64) -> Result<Vec<RemoteEvent>> {
        let (from, to) = (iso_date(start), iso_date(end));
        let mut events = Vec::new();
        self.pages(
            &format!("/calendars/{}/events", segment(&self.calendar)),
            &[
                ("singleEvents", "true"),
                ("timeMin", &from),
                ("timeMax", &to),
                ("maxResults", EVENT_PAGE),
            ],
            |page| {
                events.extend(items(page).iter().filter_map(|e| {
                    let event = to_event(e, page)?;
                    Some(RemoteEvent {
                        remote_id: e["id"].as_str()?.to_owned(),
                        start: event.start,
                        end: event.end,
                        data: event.to_json(),
                    })
                }));
            },
        )
        .await?;
        Ok(events)
    }

    async fn event(&self, id: &str) -> Result<Value> {
        let url = self.event_url(&self.calendar, id, &[]);
        self.send(Method::GET, &url, None).await
    }

    /// Answers event `id` (an occurrence answers just that occurrence);
    /// Google tells the organizer.
    pub async fn answer_event(&self, id: &str, answer: Answer) -> Result<()> {
        let event = self.event(id).await?;
        let mut attendees = event["attendees"].as_array().cloned().unwrap_or_default();
        let Some(me) = attendees.iter_mut().find(|a| a["self"] == true) else {
            return Err(Error::Config(
                "You're not among the people invited to that event.".into(),
            ));
        };
        me["responseStatus"] = json!(match answer {
            Answer::Accepted => "accepted",
            Answer::Tentative => "tentative",
            Answer::Declined => "declined",
        });
        // The whole list, as a patch replaces it.
        let mut body = json!({ "attendees": attendees });
        if event["attendeesOmitted"] == true {
            body["attendeesOmitted"] = json!(true);
        }
        let url = self.event_url(&self.calendar, id, &[("sendUpdates", "all")]);
        self.send(Method::PATCH, &url, Some(&body)).await?;
        Ok(())
    }

    /// The event in this calendar that an invitation with iCalendar id `uid`
    /// is to: the series for one that repeats, or with `occurrence` (its
    /// start, Unix ms) the one occurrence the invitation is about. `None`
    /// if Google didn't put it there, or the user isn't invited to it.
    pub async fn invited_event(
        &self,
        uid: &str,
        occurrence: Option<i64>,
    ) -> Result<Option<String>> {
        let mut found = None;
        self.pages(
            &format!("/calendars/{}/events", segment(&self.calendar)),
            &[("iCalUID", uid)],
            |page| {
                for e in items(page) {
                    let invited = e["attendees"]
                        .as_array()
                        .is_some_and(|all| all.iter().any(|a| a["self"] == true));
                    let this = match occurrence {
                        None => e["recurringEventId"].is_null(),
                        Some(start) => time(&e["start"]).is_some_and(|(t, _)| t == start),
                    };
                    if invited && this && e["status"] != "cancelled" {
                        found = e["id"].as_str().map(str::to_owned);
                    }
                }
            },
        )
        .await?;
        Ok(found)
    }

    /// Makes an event in calendar `calendar` from Graph's shape of it
    /// (`calendar::new_event_body`); Google sends the invitations. Returns
    /// its id. One with a `transactionId` is made once, however often it's
    /// sent.
    pub async fn create_event(&self, calendar: &str, body: &Value) -> Result<String> {
        let mut event = from_graph(body, None);
        let id = body["transactionId"].as_str();
        if let Some(id) = id {
            event["id"] = json!(id);
        }
        let url = self.url(
            &format!("/calendars/{}/events", segment(calendar)),
            &write_query(&event),
        );
        match self.send(Method::POST, &url, Some(&event)).await {
            Ok(made) => made["id"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| Error::Server("Google Calendar didn't say what it made.".into())),
            // An earlier try made it, its answer lost.
            Err(Error::Server(e)) if id.is_some() && e == ALREADY_MADE => {
                Ok(id.unwrap_or_default().to_owned())
            }
            Err(e) => Err(e),
        }
    }

    /// Changes event `id` (an occurrence, or a series) as `body`, in Graph's
    /// shape, says (`calendar::changed_event_body`); Google sends the people
    /// invited the update.
    pub async fn update_event(&self, id: &str, body: &Value) -> Result<()> {
        // A day or a time, and how a rule's end is told, go by the event's.
        let now = self.event(id).await?;
        let change = from_graph(body, Some(&now));
        let url = self.event_url(&self.calendar, id, &write_query(&change));
        self.send(Method::PATCH, &url, Some(&change)).await?;
        Ok(())
    }

    /// Deletes event `id` (an occurrence, or a series); the people invited
    /// to a meeting the user organized hear it's canceled.
    pub async fn delete_event(&self, id: &str) -> Result<()> {
        let url = self.event_url(&self.calendar, id, &[("sendUpdates", "all")]);
        self.send(Method::DELETE, &url, None).await?;
        Ok(())
    }

    /// Event `id` in Graph's shape, times in UTC.
    pub async fn event_json(&self, id: &str) -> Result<Value> {
        Ok(as_graph(&self.event(id).await?))
    }

    /// As `Graph::start_in`, `zone` by IANA's name.
    pub async fn start_in(&self, id: &str, zone: &str) -> Result<(String, Option<i64>, bool)> {
        let event = self.event(id).await?;
        let (start, all_day) = time(&event["start"]).unwrap_or_default();
        let original = time(&event["originalStartTime"]).map(|(t, _)| t);
        let wall = if all_day {
            utc_wall(start)
        } else {
            wall_in(start, zone).unwrap_or_else(|| utc_wall(start))
        };
        Ok((wall, original, all_day))
    }

    /// As `Graph::occurrence_span`, `zone` by IANA's name.
    pub async fn occurrence_span(
        &self,
        id: &str,
        start: i64,
        end: i64,
        zone: &str,
    ) -> Result<Option<(String, String)>> {
        let (from, to) = (iso_date(start), iso_date(end));
        let mut span: Option<(String, String)> = None;
        self.pages(
            &format!(
                "/calendars/{}/events/{}/instances",
                segment(&self.calendar),
                segment(id)
            ),
            &[
                ("timeMin", &from),
                ("timeMax", &to),
                ("maxResults", EVENT_PAGE),
            ],
            |page| {
                for date in items(page).iter().filter_map(|e| day_in(&e["start"], zone)) {
                    span = Some(match span.take() {
                        None => (date.clone(), date),
                        Some((first, last)) => (first.min(date.clone()), last.max(date)),
                    });
                }
            },
        )
        .await?;
        Ok(span)
    }

    /// Event `id`'s times, people and description as Google has them now.
    pub async fn event_details(&self, id: &str) -> Result<EventDetails> {
        let event = self.event(id).await?;
        let graph = as_graph(&event);
        Ok(EventDetails {
            start: time(&event["start"]).unwrap_or_default().0,
            end: time(&event["end"]).unwrap_or_default().0,
            attendees: graph["attendees"].as_array().cloned().unwrap_or_default(),
            body: graph["body"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            recurrence: graph["recurrence"].clone(),
            first: None,
        })
    }
}

/// `id` as a part of a URL's path.
fn segment(id: &str) -> String {
    // A space would be "+", which only a query reads as one.
    path(id).replace('+', "%20")
}

fn items(page: &Value) -> &[Value] {
    page["items"].as_array().map_or(&[], Vec::as_slice)
}

/// The parameters for writing `event`: the people invited hear of it, and
/// its Meet call and its files are taken as given.
fn write_query(event: &Value) -> Vec<(&'static str, &'static str)> {
    let mut query = vec![("sendUpdates", "all")];
    if !event["conferenceData"].is_null() {
        query.push(("conferenceDataVersion", "1"));
    }
    if !event["attachments"].is_null() {
        query.push(("supportsAttachments", "true"));
    }
    query
}

// ---- errors ----

const ALREADY_MADE: &str = "Google Calendar has an event with that id already.";

/// Why Google refused, by its own word for it.
fn reason(said: &Value) -> &str {
    let error = &said["error"];
    // Google's newer services say it under `details`.
    error["details"]
        .as_array()
        .and_then(|all| all.iter().find_map(|d| d["reason"].as_str()))
        .or_else(|| error["errors"][0]["reason"].as_str())
        .unwrap_or_default()
}

fn too_fast(status: StatusCode, said: &Value) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::FORBIDDEN
            && matches!(
                reason(said),
                "rateLimitExceeded" | "userRateLimitExceeded" | "RATE_LIMIT_EXCEEDED"
            )
}

fn refused(status: StatusCode, said: &Value) -> Error {
    let detail = said["error"]["message"]
        .as_str()
        .map_or_else(|| status.to_string(), str::to_owned);
    match (status, reason(said)) {
        (StatusCode::UNAUTHORIZED, _) => crate::google::signed_out(),
        (_, "accessNotConfigured" | "SERVICE_DISABLED") => Error::Server(
            "The Google Calendar API is off in the Google Cloud project spark-rs signs in with. \
             Turn it on there, and try again in a few minutes."
                .into(),
        ),
        (_, "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT") => {
            crate::google::signed_out()
        }
        (StatusCode::NOT_FOUND | StatusCode::GONE, _) => Error::Gone,
        (StatusCode::CONFLICT, _) => Error::Server(ALREADY_MADE.into()),
        (s, _) if s.is_server_error() => Error::network(HOST, detail),
        _ => Error::Server(format!("Google Calendar: {detail}")),
    }
}

// ---- times ----

/// A Google start or end as Unix ms, and whether it's a day, which is read
/// as a UTC midnight.
fn time(t: &Value) -> Option<(i64, bool)> {
    if let Some(date) = t["date"].as_str() {
        return Some((parse_iso_date(&format!("{date}T00:00:00Z"))?, true));
    }
    let at: Timestamp = t["dateTime"].as_str()?.parse().ok()?;
    Some((at.as_millisecond(), false))
}

/// `ms` on the clock of `zone` (IANA's name): "2026-10-27T09:30:00". `None`
/// for a zone that isn't known.
fn wall_in(ms: i64, zone: &str) -> Option<String> {
    let zone = TimeZone::get(zone).ok()?;
    let at = zone.to_datetime(Timestamp::from_millisecond(ms).ok()?);
    Some(at.strftime("%Y-%m-%dT%H:%M:%S").to_string())
}

/// The day ("2026-10-27") a Google start is on in `zone`.
fn day_in(t: &Value, zone: &str) -> Option<String> {
    let (ms, all_day) = time(t)?;
    let wall = if all_day { None } else { wall_in(ms, zone) };
    Some(wall.unwrap_or_else(|| utc_wall(ms)).get(..10)?.to_owned())
}

/// When a series starts, on its own clock: what its rule goes by.
struct Start {
    date: String,
    /// "09:30:00".
    time: String,
    /// IANA's name; empty for days.
    zone: String,
    all_day: bool,
}

impl Start {
    fn of(t: &Value) -> Self {
        let (ms, all_day) = time(t).unwrap_or_default();
        let zone = t["timeZone"].as_str().unwrap_or("UTC");
        let wall = if all_day { None } else { wall_in(ms, zone) };
        let wall = wall.unwrap_or_else(|| utc_wall(ms));
        Self {
            date: wall.get(..10).unwrap_or_default().to_owned(),
            time: wall.get(11..).unwrap_or_default().to_owned(),
            zone: if all_day { "" } else { zone }.to_owned(),
            all_day,
        }
    }
}

// ---- repeat rules ----

const DAYS: [(&str, &str); 7] = [
    ("SU", "sunday"),
    ("MO", "monday"),
    ("TU", "tuesday"),
    ("WE", "wednesday"),
    ("TH", "thursday"),
    ("FR", "friday"),
    ("SA", "saturday"),
];
const WEEKS: [(&str, &str); 5] = [
    ("1", "first"),
    ("2", "second"),
    ("3", "third"),
    ("4", "fourth"),
    ("-1", "last"),
];

fn named<'a>(names: &[(&str, &'a str)], code: &str) -> Option<&'a str> {
    names
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, name)| *name)
}

fn coded<'a>(names: &[(&'a str, &str)], name: &str) -> Option<&'a str> {
    names
        .iter()
        .find(|(_, n)| *n == name)
        .map(|(code, _)| *code)
}

/// Google's `recurrence` (iCalendar lines) for a series starting at `start`,
/// as Graph's. A rule Graph has no pattern for comes as one the editor
/// doesn't know either, on no days, with its text in `rule`; it's kept as it
/// is. Lines besides the rule (days left out) are in `rest`.
fn rule_to_graph(lines: &[Value], start: &Start) -> Value {
    let lines: Vec<&str> = lines.iter().filter_map(Value::as_str).collect();
    let Some(at) = lines.iter().position(|l| l.starts_with("RRULE:")) else {
        return Value::Null;
    };
    let rest: Vec<&str> = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .map(|(_, l)| *l)
        .collect();
    let parts: Vec<(String, &str)> = lines[at]["RRULE:".len()..]
        .split(';')
        .filter_map(|p| p.split_once('='))
        .map(|(name, value)| (name.to_ascii_uppercase(), value))
        .collect();
    let part = |name: &str| parts.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
    let pattern = pattern(&parts, start).unwrap_or_else(|| {
        let rule: Vec<String> = parts
            .iter()
            .filter(|(name, _)| name != "UNTIL" && name != "COUNT")
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        json!({
            "type": "relativeMonthly",
            "interval": part("INTERVAL").and_then(|i| i.parse::<u32>().ok()).unwrap_or(1),
            "daysOfWeek": [],
            "rule": rule.join(";"),
        })
    });
    let mut range = json!({
        "type": "noEnd",
        "startDate": start.date,
        "recurrenceTimeZone": start.zone,
    });
    if let Some(times) = part("COUNT").and_then(|c| c.parse::<u32>().ok()) {
        range["type"] = json!("numbered");
        range["numberOfOccurrences"] = json!(times);
    } else if let Some(date) = part("UNTIL").and_then(|until| last_day(until, start)) {
        range["type"] = json!("endDate");
        range["endDate"] = json!(date);
    }
    let mut rule = json!({ "pattern": pattern, "range": range });
    if !rest.is_empty() {
        rule["rest"] = json!(rest);
    }
    rule
}

/// Graph's pattern for an RRULE's parts, if it has one.
fn pattern(parts: &[(String, &str)], start: &Start) -> Option<Value> {
    let part = |name: &str| parts.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
    let only = |known: &[&str]| {
        parts.iter().all(|(name, _)| {
            ["FREQ", "INTERVAL", "UNTIL", "COUNT", "WKST"].contains(&name.as_str())
                || known.contains(&name.as_str())
        })
    };
    let interval: u32 = part("INTERVAL").unwrap_or("1").parse().ok()?;
    let own_day = DAYS[weekday(&start.date)].1;
    // The day of the month, and the month, where the rule leaves them to
    // the series' first day.
    let date = |range| {
        start
            .date
            .get(range)
            .and_then(|n: &str| n.parse::<u32>().ok())
    };
    let month_day = match part("BYMONTHDAY") {
        Some(day) => day.parse::<u32>().ok().filter(|d| (1..=31).contains(d)),
        None => date(8..10),
    };
    let month = match part("BYMONTH") {
        Some(month) => month.parse::<u32>().ok().filter(|m| (1..=12).contains(m)),
        None => date(5..7),
    };
    // "On the second Tuesday" (2TU), or on the last of several days
    // (MO,TU,WE,TH,FR with BYSETPOS=-1).
    let on_the = || -> Option<(Vec<&str>, &str)> {
        let days = part("BYDAY")?;
        if let Some(week) = part("BYSETPOS") {
            let days: Option<Vec<&str>> = days.split(',').map(|d| named(&DAYS, d)).collect();
            return Some((days?, named(&WEEKS, week)?));
        }
        let (week, day) = days.split_at_checked(days.len().checked_sub(2)?)?;
        let week = week.trim_start_matches('+');
        Some((vec![named(&DAYS, day)?], named(&WEEKS, week)?))
    };
    match part("FREQ")? {
        "DAILY" if only(&[]) => Some(json!({ "type": "daily", "interval": interval })),
        "WEEKLY" if only(&["BYDAY"]) => {
            let days: Vec<&str> = match part("BYDAY") {
                Some(days) => days
                    .split(',')
                    .map(|d| named(&DAYS, d))
                    .collect::<Option<_>>()?,
                None => vec![own_day],
            };
            Some(json!({
                "type": "weekly",
                "interval": interval,
                "daysOfWeek": days,
                "firstDayOfWeek": named(&DAYS, part("WKST").unwrap_or("MO"))?,
            }))
        }
        "MONTHLY" if only(&["BYMONTHDAY"]) => Some(json!({
            "type": "absoluteMonthly",
            "interval": interval,
            "dayOfMonth": month_day?,
        })),
        "MONTHLY" if only(&["BYDAY", "BYSETPOS"]) => {
            let (days, week) = on_the()?;
            Some(json!({
                "type": "relativeMonthly",
                "interval": interval,
                "daysOfWeek": days,
                "index": week,
            }))
        }
        "YEARLY" if only(&["BYMONTH", "BYMONTHDAY"]) => Some(json!({
            "type": "absoluteYearly",
            "interval": interval,
            "dayOfMonth": month_day?,
            "month": month?,
        })),
        "YEARLY" if only(&["BYMONTH", "BYDAY", "BYSETPOS"]) && part("BYMONTH").is_some() => {
            let (days, week) = on_the()?;
            Some(json!({
                "type": "relativeYearly",
                "interval": interval,
                "daysOfWeek": days,
                "index": week,
                "month": month?,
            }))
        }
        _ => None,
    }
}

/// Graph's `recurrence` as Google's lines, for a series starting at `start`.
/// `making` a new series leaves out days added to the old one by hand,
/// which the old one keeps.
fn rule_from_graph(rule: &Value, start: &Start, making: bool) -> Vec<String> {
    let pattern = &rule["pattern"];
    let interval = pattern["interval"].as_u64().unwrap_or(1).max(1);
    let days: Vec<&str> = pattern["daysOfWeek"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| coded(&DAYS, d.as_str()?))
        .collect();
    let days = days.join(",");
    let week = pattern["index"]
        .as_str()
        .and_then(|i| coded(&WEEKS, i))
        .unwrap_or("1");
    // One day has its week with it; several (weekdays) share it.
    let on_the = if days.contains(',') {
        format!("BYDAY={days};BYSETPOS={week}")
    } else {
        format!("BYDAY={week}{days}")
    };
    let day = pattern["dayOfMonth"].as_u64().unwrap_or(1);
    let month = pattern["month"].as_u64().unwrap_or(1);
    let every = |freq: &str, on: String| {
        let interval = match interval {
            1 => String::new(),
            n => format!(";INTERVAL={n}"),
        };
        format!("FREQ={freq}{interval}{on}")
    };
    let mut text = match (pattern["rule"].as_str(), pattern["type"].as_str()) {
        (Some(rule), _) => rule.to_owned(),
        (None, Some("weekly")) => {
            let first = pattern["firstDayOfWeek"].as_str().unwrap_or("sunday");
            let first = coded(&DAYS, first).unwrap_or("SU");
            every("WEEKLY", format!(";WKST={first};BYDAY={days}"))
        }
        (None, Some("absoluteMonthly")) => every("MONTHLY", format!(";BYMONTHDAY={day}")),
        (None, Some("relativeMonthly")) => every("MONTHLY", format!(";{on_the}")),
        (None, Some("absoluteYearly")) => {
            every("YEARLY", format!(";BYMONTH={month};BYMONTHDAY={day}"))
        }
        (None, Some("relativeYearly")) => every("YEARLY", format!(";BYMONTH={month};{on_the}")),
        _ => every("DAILY", String::new()),
    };
    let range = &rule["range"];
    match range["type"].as_str() {
        Some("numbered") => {
            let times = range["numberOfOccurrences"].as_u64().unwrap_or(1).max(1);
            text.push_str(&format!(";COUNT={times}"));
        }
        Some("endDate") => {
            let date = range["endDate"].as_str().unwrap_or_default();
            text.push_str(&format!(";UNTIL={}", until(date, start)));
        }
        _ => {}
    }
    let rest = rule["rest"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|l| !(making && l.starts_with("RDATE")));
    std::iter::once(format!("RRULE:{text}"))
        .chain(rest.map(str::to_owned))
        .collect()
}

/// An RRULE's UNTIL for a series ending on `date`: that day, or for times
/// its end on the series' clock, in UTC.
fn until(date: &str, start: &Start) -> String {
    let day = date.replace('-', "");
    if start.all_day {
        return day;
    }
    let end = || {
        let end: DateTime = format!("{date}T23:59:59").parse().ok()?;
        let end = TimeZone::get(&start.zone).ok()?.to_timestamp(end).ok()?;
        Some(end.strftime("%Y%m%dT%H%M%SZ").to_string())
    };
    end().unwrap_or_else(|| format!("{day}T235959Z"))
}

/// The last day ("2026-12-31") an occurrence can be on for an RRULE's UNTIL.
fn last_day(until: &str, start: &Start) -> Option<String> {
    let date: Date = until.get(..8)?.parse().ok()?;
    let Some(time) = until.get(9..15).filter(|_| !start.all_day) else {
        return Some(date.to_string());
    };
    let at: DateTime = format!("{date}T{time}").parse().ok()?;
    let zone = TimeZone::get(&start.zone).ok();
    let there = match zone.filter(|_| until.ends_with('Z')) {
        Some(zone) => zone.to_datetime(TimeZone::UTC.to_timestamp(at).ok()?),
        None => at,
    };
    let day = there.date().to_string();
    // One that would start later that day isn't in it.
    Some(if there.strftime("%H:%M:%S").to_string() < start.time {
        add_days(&day, -1)
    } else {
        day
    })
}

// ---- events, in and out of Graph's shape ----

/// A Google event as Graph would give it: what changing it goes by.
fn as_graph(e: &Value) -> Value {
    let at = |key: &str| {
        let (ms, _) = time(&e[key]).unwrap_or_default();
        json!({ "dateTime": utc_wall(ms), "timeZone": "UTC" })
    };
    let attendees: Vec<Value> = e["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let kind = if a["resource"] == true {
                "resource"
            } else if a["optional"] == true {
                "optional"
            } else {
                "required"
            };
            json!({
                "emailAddress": {
                    "address": a["email"],
                    "name": a["displayName"].as_str().or(a["email"].as_str()),
                },
                "type": kind,
                "google": a,
            })
        })
        .collect();
    let recurrence = e["recurrence"].as_array().map_or(Value::Null, |lines| {
        rule_to_graph(lines, &Start::of(&e["start"]))
    });
    let mut kept: Map<String, Value> = KEPT
        .iter()
        .filter(|key| !e[**key].is_null())
        .map(|key| ((*key).to_owned(), e[*key].clone()))
        .collect();
    kept.insert("organizer".into(), e["organizer"]["email"].clone());
    let mut graph = json!({
        "subject": e["summary"].as_str().unwrap_or_default(),
        "start": at("start"),
        "end": at("end"),
        "isAllDay": e["start"]["date"].is_string(),
        "originalStartTimeZone": e["start"]["timeZone"].as_str().unwrap_or_default(),
        "attendees": attendees,
        "body": {
            "contentType": "html",
            "content": e["description"].as_str().unwrap_or_default(),
        },
        "isOnlineMeeting": has_meet(e),
        "recurrence": recurrence,
        "google": kept,
    });
    if let Some(location) = e["location"].as_str() {
        graph["location"] = json!({ "displayName": location });
    }
    graph
}

/// Google's fields for `body`, in Graph's shape: for a new event, or for a
/// change to `now`, the event as Google has it.
fn from_graph(body: &Value, now: Option<&Value>) -> Value {
    let mut event = Map::new();
    let kept = body["google"].as_object();
    for (key, value) in kept.into_iter().flatten() {
        if key != "organizer" {
            event.insert(key.clone(), value.clone());
        }
    }
    if let Some(title) = body["subject"].as_str() {
        event.insert("summary".into(), json!(title));
    }
    let all_day = body["isAllDay"]
        .as_bool()
        .unwrap_or_else(|| now.is_some_and(|e| e["start"]["date"].is_string()));
    for key in ["start", "end"] {
        let Some(wall) = body[key]["dateTime"].as_str() else {
            continue;
        };
        let mut at = if all_day {
            json!({ "date": wall.get(..10) })
        } else {
            json!({ "dateTime": wall.get(..19), "timeZone": body[key]["timeZone"] })
        };
        if now.is_some() {
            // A day in place of a time, or back: the other one goes.
            for gone in ["date", "dateTime", "timeZone"] {
                if at.get(gone).is_none() {
                    at[gone] = Value::Null;
                }
            }
        }
        event.insert(key.into(), at);
    }
    if let Some(place) = body["location"]["displayName"].as_str() {
        event.insert("location".into(), json!(place));
    }
    if let Some(notes) = body["body"]["content"].as_str() {
        let notes = if body["body"]["contentType"] == "html" {
            // Lines as Google's own editor writes them.
            notes
                .replace("<div><br></div>", "<br>")
                .replace("<div>", "")
                .replace("</div>", "<br>")
        } else {
            notes.to_owned()
        };
        event.insert("description".into(), json!(notes));
    }
    if let Some(people) = body["attendees"].as_array() {
        let organizer = body["google"]["organizer"].as_str();
        let people: Vec<Value> = people.iter().map(|a| guest(a, organizer)).collect();
        event.insert("attendees".into(), json!(people));
    }
    if let Some(on) = body["isReminderOn"].as_bool() {
        // The alert is a notification; reminders by email stay.
        let current = now.map_or(&body["google"]["reminders"], |e| &e["reminders"]);
        let mut overrides: Vec<Value> = current["overrides"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["method"] != "popup")
            .cloned()
            .collect();
        if on {
            let minutes = body["reminderMinutesBeforeStart"].as_i64().unwrap_or(0);
            overrides.push(json!({ "method": "popup", "minutes": minutes }));
        }
        event.insert(
            "reminders".into(),
            json!({ "useDefault": false, "overrides": overrides }),
        );
    }
    if let Some(show) = body["showAs"].as_str() {
        let transparency = if show == "free" {
            "transparent"
        } else {
            "opaque"
        };
        event.insert("transparency".into(), json!(transparency));
    }
    if let Some(sensitivity) = body["sensitivity"].as_str() {
        let visibility = if sensitivity == "private" {
            "private"
        } else {
            "default"
        };
        event.insert("visibility".into(), json!(visibility));
    }
    if body["isOnlineMeeting"] == true {
        event.insert(
            "conferenceData".into(),
            json!({ "createRequest": {
                "requestId": request_id(),
                "conferenceSolutionKey": { "type": "hangoutsMeet" },
            }}),
        );
    }
    match body.get("recurrence") {
        None => {}
        Some(Value::Null) if now.is_none() => {}
        Some(Value::Null) => {
            event.insert("recurrence".into(), Value::Null);
        }
        Some(rule) => {
            // By where it starts once changed, else where it does now.
            let start = match (body["start"]["dateTime"].as_str(), now) {
                (None, Some(now)) => Start::of(&now["start"]),
                (wall, _) => Start {
                    date: wall.and_then(|w| w.get(..10)).unwrap_or_default().into(),
                    time: wall.and_then(|w| w.get(11..19)).unwrap_or_default().into(),
                    zone: body["start"]["timeZone"].as_str().unwrap_or("UTC").into(),
                    all_day,
                },
            };
            let lines = rule_from_graph(rule, &start, now.is_none());
            event.insert("recurrence".into(), json!(lines));
        }
    }
    event.into()
}

/// Someone invited, as Google has them, or from Graph's shape: a new guest,
/// or one of a series made anew, who hasn't answered it yet unless they're
/// its `organizer`.
fn guest(a: &Value, organizer: Option<&str>) -> Value {
    if a["google"].is_object() {
        return a["google"].clone();
    }
    let address = a["emailAddress"]["address"].as_str().unwrap_or_default();
    let mut guest = json!({ "email": address });
    if let Some(name) = a["emailAddress"]["name"].as_str().filter(|n| *n != address) {
        guest["displayName"] = json!(name);
    }
    match a["type"].as_str() {
        Some("optional") => guest["optional"] = json!(true),
        Some("resource") => guest["resource"] = json!(true),
        _ => {}
    }
    if organizer.is_some_and(|o| o.eq_ignore_ascii_case(address)) {
        guest["responseStatus"] = json!("accepted");
    }
    guest
}

/// A name for a new Meet call, so asking twice makes one.
fn request_id() -> String {
    let mut id = [0u8; 16];
    // Without randomness, the time does.
    if getrandom::fill(&mut id).is_err() {
        return spark_store::now_ms().to_string();
    }
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn has_meet(e: &Value) -> bool {
    e["hangoutLink"].is_string()
        || e["conferenceData"]["conferenceSolution"]["key"]["type"] == "hangoutsMeet"
}

// ---- what the calendar shows ----

fn to_calendar(c: &Value) -> Option<RemoteCalendar> {
    let id = c["id"].as_str()?;
    let primary = c["primary"] == true;
    let name = c["summaryOverride"]
        .as_str()
        .or_else(|| c["summary"].as_str())
        .unwrap_or_default();
    Some(RemoteCalendar {
        remote_id: id.to_owned(),
        // Google names the main one by its address, which its account says.
        name: if primary && name == id {
            "Calendar"
        } else {
            name
        }
        .to_owned(),
        color: c["backgroundColor"].as_str().map(str::to_ascii_lowercase),
        is_default: primary,
        own: primary || c["accessRole"] == "owner",
    })
}

/// An event of a listing's `page`; `None` for one without times, and for
/// where the user works that day, which isn't an event.
fn to_event(e: &Value, page: &Value) -> Option<Event> {
    if e["eventType"] == "workingLocation" || e["status"] == "cancelled" {
        return None;
    }
    let (start, all_day) = time(&e["start"])?;
    let (mut end, _) = time(&e["end"])?;
    if all_day {
        end = end.max(start + DAY_MS);
    }
    let trimmed = |v: &Value| {
        v.as_str()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let location = trimmed(&e["location"]);
    let description = plain(e["description"].as_str().unwrap_or_default());
    let video = e["conferenceData"]["entryPoints"]
        .as_array()
        .and_then(|all| all.iter().find(|p| p["entryPointType"] == "video"));
    let call_link = e["hangoutLink"]
        .as_str()
        .or_else(|| video?["uri"].as_str())
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned)
        .or_else(|| location.as_deref().and_then(meeting_url))
        .or_else(|| meeting_url(&description));
    let guests = || e["attendees"].as_array().into_iter().flatten();
    let organizer = person(&e["organizer"], Some(Answer::Accepted));
    let me = guests().find(|a| a["self"] == true);
    // Nothing to answer where the user isn't asked: an event put in the
    // calendar, a holiday, or someone else's calendar.
    let own = page["accessRole"] == "owner";
    let response = if e["organizer"]["self"] == true || !own {
        Response::Organizer
    } else {
        match me.map(|a| a["responseStatus"].as_str()) {
            None => Response::Organizer,
            Some(Some("accepted")) => Response::Accepted,
            Some(Some("tentative")) => Response::Tentative,
            Some(Some("declined")) => Response::Declined,
            Some(_) => Response::None,
        }
    };
    Some(Event {
        title: trimmed(&e["summary"]).unwrap_or_default(),
        start,
        end,
        all_day,
        location,
        call_link,
        notes: Some(without_boilerplate(&description)).filter(|n| !n.is_empty()),
        web_link: e["htmlLink"].as_str().map(str::to_owned),
        attendees: guests()
            .filter(|a| a["resource"] != true && a["organizer"] != true)
            .filter_map(|a| person(a, answer(a)))
            .collect(),
        organizer,
        response,
        response_requested: true,
        canceled: false,
        repeats: e["recurringEventId"].is_string(),
        show_as: if e["transparency"] == "transparent" {
            ShowAs::Free
        } else if e["eventType"] == "outOfOffice" {
            ShowAs::Oof
        } else if e["status"] == "tentative" {
            ShowAs::Tentative
        } else {
            ShowAs::Busy
        },
        // An event seen only as busy comes without its title.
        private: matches!(e["visibility"].as_str(), Some("private" | "confidential"))
            || page["accessRole"] == "freeBusyReader",
        reminder: reminder(e, page, all_day),
        series: e["recurringEventId"].as_str().map(str::to_owned),
        online_meeting: has_meet(e),
    })
}

/// How many minutes before it Google notifies the user of `e`: the last
/// notification before it starts. An all-day event left to the calendar's
/// defaults has none here, as Google doesn't say those.
fn reminder(e: &Value, page: &Value, all_day: bool) -> Option<i64> {
    let set = if e["reminders"]["useDefault"] == true {
        if all_day {
            return None;
        }
        &page["defaultReminders"]
    } else {
        &e["reminders"]["overrides"]
    };
    set.as_array()?
        .iter()
        .filter(|r| r["method"] == "popup")
        .filter_map(|r| r["minutes"].as_i64())
        .min()
}

fn answer(a: &Value) -> Option<Answer> {
    match a["responseStatus"].as_str()? {
        "accepted" => Some(Answer::Accepted),
        "tentative" => Some(Answer::Tentative),
        "declined" => Some(Answer::Declined),
        _ => None,
    }
}

fn person(p: &Value, answer: Option<Answer>) -> Option<Person> {
    let address = p["email"].as_str().filter(|a| !a.is_empty())?;
    Some(Person {
        name: p["displayName"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(address)
            .to_owned(),
        address: address.to_owned(),
        answer,
    })
}

/// A description's text: Google's editor writes HTML, other apps plain text.
fn plain(description: &str) -> String {
    let lower = description.to_ascii_lowercase();
    let html = ["<br", "</", "<p>", "<li>", "&nbsp;", "&amp;"]
        .iter()
        .any(|tag| lower.contains(tag));
    if !html {
        return description.trim().to_owned();
    }
    let broken = description
        .replace('\n', "<br>")
        .replace("<li>", "<br>- ")
        .replace("</div>", "</div><br>");
    html_to_text(&broken).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recurrence::{Ends, Every, Repeat, ended_before};

    fn at(date: &str, time: &str, zone: &str) -> Start {
        Start {
            date: date.into(),
            time: time.into(),
            zone: zone.into(),
            all_day: zone.is_empty(),
        }
    }

    /// Tuesday, 09:30 in Los Angeles.
    fn tuesday() -> Start {
        at("2026-10-27", "09:30:00", "America/Los_Angeles")
    }

    fn ms(utc: &str) -> i64 {
        parse_iso_date(utc).unwrap()
    }

    #[test]
    fn rules_go_to_graph_and_back() {
        for (rule, back) in [
            ("FREQ=DAILY;INTERVAL=3", None),
            // The day is the first one's, the week's start Google's default.
            ("FREQ=WEEKLY", Some("FREQ=WEEKLY;WKST=MO;BYDAY=TU")),
            ("FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=MO,WE", None),
            ("FREQ=MONTHLY", Some("FREQ=MONTHLY;BYMONTHDAY=27")),
            (
                "FREQ=MONTHLY;BYDAY=2TU;COUNT=5",
                Some("FREQ=MONTHLY;BYDAY=2TU;COUNT=5"),
            ),
            ("FREQ=MONTHLY;BYDAY=-1FR", None),
            ("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", None),
            ("FREQ=YEARLY", Some("FREQ=YEARLY;BYMONTH=10;BYMONTHDAY=27")),
            ("FREQ=YEARLY;BYMONTH=10;BYDAY=4TU", None),
            // Ones Graph has no pattern for stay as they are.
            ("FREQ=MONTHLY;BYMONTHDAY=1,15", None),
            ("FREQ=MONTHLY;BYDAY=5TU", None),
            ("FREQ=DAILY;BYDAY=MO,TU;UNTIL=20261231T075959Z", None),
        ] {
            let lines = json!([format!("RRULE:{rule}")]);
            let graph = rule_to_graph(lines.as_array().unwrap(), &tuesday());
            let expected = format!("RRULE:{}", back.unwrap_or(rule));
            assert_eq!(rule_from_graph(&graph, &tuesday(), false), [expected]);
            let known = !["1,15", "5TU", "DAILY;BYDAY", "MO,TU,WE"]
                .iter()
                .any(|r| rule.contains(r));
            assert_eq!(Repeat::from_graph(&graph).is_some(), known, "{rule}");
        }
        let lines = json!([
            "EXDATE;TZID=America/Los_Angeles:20261103T093000",
            "RRULE:FREQ=WEEKLY",
            "RDATE:20261105T173000Z"
        ]);
        let graph = rule_to_graph(lines.as_array().unwrap(), &tuesday());
        assert_eq!(rule_from_graph(&graph, &tuesday(), false).len(), 3);
        assert_eq!(rule_from_graph(&graph, &tuesday(), true).len(), 2);
        assert!(rule_to_graph(&[], &tuesday()).is_null());
    }

    #[test]
    fn a_rules_end_is_the_last_day_on_the_series_clock() {
        let ends = |until: &str, start: &Start| {
            let lines = [json!(format!("RRULE:FREQ=DAILY;UNTIL={until}"))];
            rule_to_graph(&lines, start)["range"]["endDate"].clone()
        };
        // Midnight's end in Los Angeles, in winter and summer time.
        assert_eq!(ends("20261231T075959Z", &tuesday()), "2026-12-30");
        assert_eq!(ends("20260701T065959Z", &tuesday()), "2026-06-30");
        // The last one's own start, and a moment before it.
        assert_eq!(ends("20261230T173000Z", &tuesday()), "2026-12-30");
        assert_eq!(ends("20261230T172959Z", &tuesday()), "2026-12-29");
        assert_eq!(ends("20261230", &tuesday()), "2026-12-30");
        let day = at("2026-10-27", "00:00:00", "");
        assert_eq!(ends("20261230", &day), "2026-12-30");
        assert_eq!(until("2026-12-30", &tuesday()), "20261231T075959Z");
        assert_eq!(until("2026-06-30", &tuesday()), "20260701T065959Z");
        assert_eq!(until("2026-12-30", &day), "20261230");
        // Split before November 10: ended there, whatever its rule.
        let lines = [json!("RRULE:FREQ=MONTHLY;BYMONTHDAY=1,15;COUNT=9")];
        let ended = ended_before(&rule_to_graph(&lines, &tuesday()), "2026-11-10");
        assert_eq!(
            rule_from_graph(&ended, &tuesday(), false),
            ["RRULE:FREQ=MONTHLY;BYMONTHDAY=1,15;UNTIL=20261110T075959Z"]
        );
    }

    #[test]
    fn google_events_become_what_the_calendar_shows() {
        let page = json!({
            "accessRole": "owner",
            "defaultReminders": [
                { "method": "email", "minutes": 5 },
                { "method": "popup", "minutes": 30 },
                { "method": "popup", "minutes": 10 }
            ]
        });
        let e = json!({
            "id": "e1_20261027T163000Z",
            "status": "confirmed",
            "htmlLink": "https://www.google.com/calendar/event?eid=1",
            "summary": " Q4 planning ",
            "description": "Agenda:<br><b>Numbers</b> &amp; plans<ul><li>One</li></ul>",
            "location": "Room 4",
            "organizer": { "email": "priya@example.com", "displayName": "Priya" },
            "start": { "dateTime": "2026-10-27T09:30:00-07:00", "timeZone": "America/Los_Angeles" },
            "end": { "dateTime": "2026-10-27T10:15:00-07:00", "timeZone": "America/Los_Angeles" },
            "recurringEventId": "e1",
            "attendees": [
                { "email": "priya@example.com", "organizer": true, "responseStatus": "accepted" },
                { "email": "ana@gmail.example", "self": true, "responseStatus": "needsAction" },
                { "email": "sam@example.com", "displayName": "Sam", "responseStatus": "tentative" },
                { "email": "room4@resource.example", "resource": true, "responseStatus": "accepted" }
            ],
            "hangoutLink": "https://meet.google.com/abc-defg-hij",
            "reminders": { "useDefault": true }
        });
        let event = to_event(&e, &page).unwrap();
        assert_eq!(event.title, "Q4 planning");
        assert_eq!(event.start, ms("2026-10-27T16:30:00Z"));
        assert_eq!(event.end - event.start, 45 * 60_000);
        assert_eq!(event.response, Response::None);
        assert_eq!(event.series.as_deref(), Some("e1"));
        assert!(event.repeats && event.online_meeting && !event.private);
        assert_eq!(event.reminder, Some(10));
        let link = event.call_link.as_deref();
        assert_eq!(link, Some("https://meet.google.com/abc-defg-hij"));
        let notes = event.notes.as_deref().unwrap();
        assert!(
            notes.starts_with("Agenda:\n") && notes.contains("Numbers"),
            "{notes}"
        );
        assert!(
            notes.contains("& plans") && notes.contains("- One"),
            "{notes}"
        );
        let names: Vec<_> = event
            .attendees
            .iter()
            .map(|p| (&*p.name, p.answer))
            .collect();
        assert_eq!(
            names,
            [
                ("ana@gmail.example", None),
                ("Sam", Some(Answer::Tentative))
            ],
            "no organizer twice, no rooms"
        );

        // Someone else's calendar has nothing to answer.
        let theirs = json!({ "accessRole": "reader" });
        assert_eq!(to_event(&e, &theirs).unwrap().response, Response::Organizer);

        let day = json!({
            "id": "d1",
            "summary": "Offsite",
            "start": { "date": "2026-10-24" },
            "end": { "date": "2026-10-26" },
            "transparency": "transparent",
            "visibility": "private",
            "organizer": { "email": "ana@gmail.example", "self": true },
            "reminders": { "useDefault": true }
        });
        let event = to_event(&day, &page).unwrap();
        assert!(event.all_day && event.private);
        assert_eq!(event.start, ms("2026-10-24T00:00:00Z"));
        assert_eq!(event.end, ms("2026-10-26T00:00:00Z"));
        assert_eq!(event.show_as, ShowAs::Free);
        assert_eq!(event.response, Response::Organizer);
        assert_eq!(event.reminder, None);
        let mut home = day.clone();
        home["eventType"] = json!("workingLocation");
        assert_eq!(to_event(&home, &page), None);
    }

    #[test]
    fn changes_are_told_in_googles_words() {
        let now = json!({
            "start": { "dateTime": "2026-10-27T09:30:00-07:00", "timeZone": "America/Los_Angeles" },
            "reminders": { "useDefault": false, "overrides": [
                { "method": "email", "minutes": 60 }, { "method": "popup", "minutes": 10 }
            ]}
        });
        let change = from_graph(
            &json!({
                "subject": "Offsite",
                "isAllDay": true,
                "start": { "dateTime": "2026-10-28T00:00:00", "timeZone": "America/Los_Angeles" },
                "end": { "dateTime": "2026-10-29T00:00:00", "timeZone": "America/Los_Angeles" },
                "showAs": "free",
                "sensitivity": "normal",
                "isReminderOn": true,
                "reminderMinutesBeforeStart": 720,
                "recurrence": null,
            }),
            Some(&now),
        );
        assert_eq!(
            change,
            json!({
                "summary": "Offsite",
                "start": { "date": "2026-10-28", "dateTime": null, "timeZone": null },
                "end": { "date": "2026-10-29", "dateTime": null, "timeZone": null },
                "transparency": "transparent",
                "visibility": "default",
                "reminders": { "useDefault": false, "overrides": [
                    { "method": "email", "minutes": 60 }, { "method": "popup", "minutes": 720 }
                ]},
                "recurrence": null,
            })
        );
        // A new one, repeating, with a call.
        let rule = Repeat {
            every: Every::Week,
            interval: 1,
            weekdays: vec![2],
            nth: None,
            day: None,
            month: None,
            ends: Ends::On {
                date: "2026-12-01".into(),
            },
        };
        let zone = "America/Los_Angeles";
        let made = from_graph(
            &json!({
                "subject": "Standup",
                "start": { "dateTime": "2026-10-27T09:30:00", "timeZone": zone },
                "end": { "dateTime": "2026-10-27T10:00:00", "timeZone": zone },
                "isAllDay": false,
                "attendees": [{ "emailAddress": { "address": "sam@example.com", "name": "Sam" }, "type": "required" }],
                "isOnlineMeeting": true,
                "recurrence": rule.to_graph("2026-10-27", zone),
            }),
            None,
        );
        assert_eq!(
            made["start"],
            json!({ "dateTime": "2026-10-27T09:30:00", "timeZone": zone })
        );
        assert_eq!(
            made["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU;UNTIL=20261202T075959Z"])
        );
        assert_eq!(
            made["attendees"],
            json!([{ "email": "sam@example.com", "displayName": "Sam" }])
        );
        let call = &made["conferenceData"]["createRequest"];
        assert_eq!(call["conferenceSolutionKey"]["type"], "hangoutsMeet");
        assert_eq!(call["requestId"].as_str().unwrap().len(), 32);
        assert!(write_query(&made).contains(&("conferenceDataVersion", "1")));
    }

    #[test]
    fn refusals_say_what_to_do() {
        let said = |reason: &str| json!({ "error": { "message": "No", "errors": [{ "reason": reason }] } });
        let forbidden = |reason| refused(StatusCode::FORBIDDEN, &said(reason));
        assert!(matches!(
            forbidden("insufficientPermissions"),
            Error::Auth(_)
        ));
        assert!(
            forbidden("accessNotConfigured")
                .to_string()
                .contains("Turn it on")
        );
        assert_eq!(forbidden("forbidden").to_string(), "Google Calendar: No");
        assert!(too_fast(StatusCode::FORBIDDEN, &said("rateLimitExceeded")));
        assert!(!too_fast(StatusCode::FORBIDDEN, &said("forbidden")));
        let newer = json!({ "error": { "message": "No", "details": [
            { "@type": "x" }, { "reason": "SERVICE_DISABLED" }
        ]}});
        let off = refused(StatusCode::FORBIDDEN, &newer).to_string();
        assert!(off.contains("Turn it on"), "{off}");
    }
}
