//! The calendar in the phone app: the events of every account that has a
//! calendar (Microsoft 365, and Google signed in with Google), as the store
//! keeps them and brought up to date from their servers, and the user's
//! answers, new events and changes, which go to those servers at once.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use spark_mail::calendar::{Event, EventDraft, Scope};
use spark_mail::invite::Answer;
use spark_mail::{CalendarStatus, Error, Result};
use spark_store::{Account, AccountKind, Store, StoredEvent};

use crate::sync::Server;
use crate::zone;

/// How long the phone waits for an account's calendar.
const REFRESH_WAIT: Duration = Duration::from_secs(20);

/// A stretch of time, [start, end) in Unix ms.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Span {
    pub start: i64,
    pub end: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CalendarView {
    id: i64,
    account: i64,
    name: String,
    /// Its own color, else its account's.
    color: String,
    is_default: bool,
    /// The user's own, where they can make and change events; not someone
    /// else's shared with them.
    own: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CalendarAccount {
    id: i64,
    label: String,
    email: String,
    /// The video call its calendar can add to an event.
    call: &'static str,
    #[serde(flatten)]
    status: CalendarStatus,
}

#[derive(Debug, Serialize)]
pub struct EventView {
    id: i64,
    calendar: i64,
    account: i64,
    /// What its calendar's server knows it by.
    remote: String,
    #[serde(flatten)]
    event: Event,
}

impl From<StoredEvent> for EventView {
    fn from(e: StoredEvent) -> Self {
        Self {
            id: e.id,
            calendar: e.calendar_id,
            account: e.account_id,
            remote: e.remote_id,
            event: Event::from_json(&e.data),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Shown {
    calendars: Vec<CalendarView>,
    /// The accounts with a calendar, or that could show one.
    accounts: Vec<CalendarAccount>,
    events: Vec<EventView>,
}

/// Whether an account has a calendar, or would if it was signed in for it.
pub fn any(server: &Server) -> Result<bool> {
    let store = server.engine.store();
    let (accounts, calendars) = (store.accounts()?, store.calendars()?);
    drop(store);
    let opens = |a: &Account| server.engine.calendar_status(a) != CalendarStatus::Unsupported;
    Ok(!calendars.is_empty() || accounts.iter().any(opens))
}

/// The calendars, with the stored events of `span`.
pub fn shown(server: &Server, span: Span) -> Result<Shown> {
    let store = server.engine.store();
    let accounts = store.accounts()?;
    let color = |c: &spark_store::Calendar| {
        let account = accounts.iter().find(|a| a.id == c.account_id);
        account.map(|a| a.color.clone()).unwrap_or_default()
    };
    let calendars: Vec<_> = store
        .calendars()?
        .into_iter()
        .map(|c| CalendarView {
            id: c.id,
            account: c.account_id,
            color: c.color.clone().unwrap_or_else(|| color(&c)),
            name: c.name,
            is_default: c.is_default,
            own: c.own,
        })
        .collect();
    let events = store.events_between(span.start, span.end)?;
    drop(store);
    let accounts = accounts.iter().map(|a| CalendarAccount {
        id: a.id,
        label: a.label.clone(),
        email: a.email.clone(),
        call: match a.kind {
            AccountKind::Gmail => "Google Meet",
            _ => "Microsoft Teams",
        },
        status: server.engine.calendar_status(a),
    });
    Ok(Shown {
        accounts: accounts
            .filter(|a| a.status != CalendarStatus::Unsupported)
            .collect(),
        calendars,
        events: events.into_iter().map(EventView::from).collect(),
    })
}

pub fn event(store: &Store, id: i64) -> Result<Option<EventView>> {
    Ok(store.event(id)?.map(EventView::from))
}

/// Reads `span` of every account's calendar. How that went for each is in
/// `Shown::accounts`.
pub async fn refresh(server: &Server, span: Span) -> Result<()> {
    let accounts = server.engine.store().accounts()?;
    join_all(accounts.iter().map(|a| refresh_one(server, a.id, span))).await;
    Ok(())
}

async fn refresh_one(server: &Server, account: i64, span: Span) {
    let reading = server
        .engine
        .refresh_calendar(account, span.start, span.end);
    // The app says so, by the account's status.
    let _ = tokio::time::timeout(REFRESH_WAIT, reading).await;
}

/// What the event editor saves.
#[derive(Debug, Deserialize)]
pub struct Edit {
    draft: EventDraft,
    /// The event as the editor opened it: only what the user changed goes
    /// to the calendar.
    before: Option<EventDraft>,
    /// A new event's own, 32 hex digits: sent again with the same one, it's
    /// made once.
    key: Option<String>,
    #[serde(flatten)]
    how: How,
}

/// Which of a repeating event's days a change is for, and where the user is.
#[derive(Debug, Deserialize)]
pub struct How {
    #[serde(default)]
    scope: Scope,
    /// The phone's time zone, by its IANA name.
    #[serde(default)]
    zone: String,
    /// What the phone shows, which is read again after.
    span: Span,
    /// The event's `EventView::remote`.
    #[serde(default)]
    remote: String,
}

fn gone(what: &str) -> Error {
    Error::Config(format!("That {what} is no longer here."))
}

fn account_of(server: &Server, id: i64) -> Result<Account> {
    let account = server.engine.store().account(id)?;
    account.ok_or_else(|| gone("account"))
}

/// The account of event `id`, if it's still the event the phone means: the
/// store can give a new event the id of a deleted one.
fn event_account(server: &Server, id: i64, remote: &str) -> Result<Account> {
    let event = server.engine.store().event(id)?;
    let event = event.filter(|e| e.remote_id == remote);
    account_of(server, event.ok_or(Error::Gone)?.account_id)
}

/// Makes an event, or with `id` changes that one. Its calendar's server
/// mails the people invited.
pub async fn save(server: &Server, id: Option<i64>, edit: Edit) -> Result<()> {
    let Edit {
        draft,
        before,
        key,
        how,
    } = edit;
    let account = match id {
        Some(id) => event_account(server, id, &how.remote)?,
        None => {
            let calendars = server.engine.store().calendars()?;
            let calendar = calendars.iter().find(|c| c.id == draft.calendar);
            account_of(server, calendar.ok_or_else(|| gone("calendar"))?.account_id)?
        }
    };
    let zone = zone::own(how.zone.parse().ok(), account.kind);
    let (engine, zone) = (&server.engine, zone.zone());
    match id {
        Some(id) => {
            let change = engine.update_event(id, &draft, before.as_ref(), how.scope, zone);
            change.await?;
        }
        None => {
            let key = key.filter(|k| k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit()));
            let made = engine.create_event_once(&draft, zone, key.as_deref());
            made.await?;
        }
    }
    refresh_one(server, account.id, how.span).await;
    Ok(())
}

/// Deletes event `id`. The people invited hear it's canceled.
pub async fn delete(server: &Server, id: i64, how: How) -> Result<()> {
    let account = event_account(server, id, &how.remote)?;
    let zone = zone::own(how.zone.parse().ok(), account.kind);
    let engine = &server.engine;
    engine.delete_event(id, how.scope, zone.zone()).await?;
    refresh_one(server, account.id, how.span).await;
    Ok(())
}

/// Answers event `id`, and tells its organizer.
pub async fn answer(server: &Server, id: i64, remote: &str, answer: Answer) -> Result<()> {
    event_account(server, id, remote)?;
    server.engine.answer_event(id, answer).await
}

/// Runs a change to the end, even if the phone that asked for it goes: cut
/// short, one could leave a repeating event half changed.
pub async fn through<F>(server: &Arc<Server>, change: impl FnOnce(Arc<Server>) -> F) -> Result<()>
where
    F: Future<Output = Result<()>> + Send + 'static,
{
    let running = tokio::spawn(change(server.clone()));
    let ended = running.await;
    ended.map_err(|e| Error::Server(format!("The change stopped halfway: {e}.")))?
}
