//! Reminders set on a phone: an email comes back to the top of its Inbox at
//! a time, unless it was answered first. They're the server's own, as snoozes
//! are; the store has how they work (`spark_store::Reminder`), and
//! `Server::wake_reminders` brings them back.

use serde::{Deserialize, Serialize};
use spark_mail::drafts::display_list;
use spark_store::{Reminder, ReminderChange, Result, Store, now_ms};

use crate::mail::recipients;

/// The reminder on a conversation: one to come, or the one that brought it
/// back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminded {
    pub id: i64,
    /// When it comes, or was to (Unix ms).
    pub at: i64,
    /// Its time came: it's in the Inbox until Done.
    pub due: bool,
    /// Only unless it's answered.
    pub if_no_reply: bool,
    /// By the user: it's about an email they received.
    pub on_received: bool,
}

impl From<&Reminder> for Reminded {
    fn from(r: &Reminder) -> Self {
        Self {
            id: r.id,
            at: r.remind_at,
            due: r.due,
            if_no_reply: r.if_no_reply,
            on_received: r.on_received,
        }
    }
}

/// A row of the Reminders list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    #[serde(flatten)]
    reminded: Reminded,
    account: i64,
    subject: String,
    /// Who it went to, or came from.
    who: String,
    /// Whoever it came from.
    address: Option<String>,
    /// The email it's about, once that's known.
    email: Option<i64>,
}

/// The reminders to come and those that did, soonest first.
pub fn list(store: &Store) -> Result<Vec<Listed>> {
    let listed = |r: Reminder| {
        let about = r.message.filter(|_| r.on_received);
        let about = about.map(|id| store.message(id)).transpose()?.flatten();
        Ok(Listed {
            reminded: Reminded::from(&r),
            account: r.account_id,
            who: match r.on_received {
                true => r.to,
                false => recipients(&display_list(&r.to)),
            },
            address: about.map(|m| m.from_address.to_lowercase()),
            subject: r.subject,
            email: r.message,
        })
    };
    store.reminders()?.into_iter().map(listed).collect()
}

/// What the user asks for: a reminder on conversations in place of any they
/// have, or without a time, none.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    ids: Vec<i64>,
    at: Option<i64>,
    #[serde(default)]
    if_no_reply: bool,
}

/// Does what's asked. Returns what undoes it.
pub fn remind(store: &mut Store, asked: &Asked) -> Result<Vec<ReminderChange>> {
    let mut changes = Vec::new();
    for &id in &asked.ids {
        let change = match asked.at {
            Some(at) => store.remind_about(id, at, asked.if_no_reply, now_ms())?,
            None => Some(store.clear_reminders(id)?),
        };
        changes.extend(change);
    }
    Ok(changes)
}

/// Undoes `changes`, the last first.
pub fn undo(store: &mut Store, changes: &[ReminderChange]) -> Result<()> {
    let mut changes = changes.iter().rev();
    changes.try_for_each(|change| store.undo_reminder_change(change))
}

/// Has a reminder come at another time, or be done without one. A time that
/// has passed undoes either on one that had come.
pub fn move_to(store: &Store, id: i64, at: Option<i64>) -> Result<()> {
    match at {
        None => store.finish_reminder(id, true),
        Some(at) if at <= now_ms() => store.reopen_reminder(id, at),
        Some(at) => store.set_reminder(id, Some(at)),
    }
}
