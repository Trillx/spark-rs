//! Spark's "Remind me": an email comes back to the top of the Inbox at the
//! chosen time, unless (with "if no reply") it was answered first, as far as
//! the last sync knows. On an email you sent, someone else's answer counts;
//! on one you received, yours does. It comes back here only: the email isn't
//! moved on the server. Until Done, the stored email it's about shows in the
//! Inbox: for one sent with a reminder, the sent one, else the one it
//! replied to.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

/// Version 16: reminders on sent mail.
pub(crate) const SCHEMA_REMINDERS: &str = "
CREATE TABLE reminders (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- The sent email's Message-ID, when it's known (not for Graph's sends).
    message_id TEXT,
    -- The stored email it replied to, if any.
    reply_to INTEGER REFERENCES messages(id) ON DELETE SET NULL,
    subject TEXT NOT NULL,
    to_list TEXT NOT NULL,
    sent_at INTEGER NOT NULL,
    remind_at INTEGER NOT NULL,
    if_no_reply INTEGER NOT NULL,
    -- 'pending' until remind_at; then 'due' (in the Inbox) until Done ('done').
    state TEXT NOT NULL DEFAULT 'pending',
    -- The stored email it came back as, once due.
    message_row INTEGER REFERENCES messages(id) ON DELETE SET NULL
);
CREATE INDEX reminders_due ON reminders(state, remind_at);
-- The Inbox looks a due reminder up by its email, for every listed message.
CREATE INDEX reminders_message ON reminders(message_row, remind_at) WHERE state = 'due';
";

/// Version 31: reminders on received mail, and when mail was set aside
/// (`Message::aside_at`).
pub(crate) const SCHEMA_ON_RECEIVED: &str = "
-- About an email the user received: their own reply answers it.
ALTER TABLE reminders ADD COLUMN on_received INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN aside_at INTEGER;
";

/// Version 32: when a reminder came due, which with the app closed is after
/// its time (it's at the top of the Inbox from then), and which mail is an
/// automatic reply by its headers (`Incoming::auto_reply`).
pub(crate) const SCHEMA_CAME_DUE: &str = "
ALTER TABLE reminders ADD COLUMN due_at INTEGER;
ALTER TABLE messages ADD COLUMN auto_reply INTEGER NOT NULL DEFAULT 0;
";

/// How long a reminder waits for its account to sync once its time has come
/// (or since spark-rs first saw that it had, after being off or asleep), so
/// a reply already on the server is seen first; then it comes due anyway.
const SYNC_GRACE_MS: i64 = 10 * 60_000;

/// A reminder to set, on an email that was just sent or a stored one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewReminder<'a> {
    pub account_id: i64,
    pub message_id: Option<&'a str>,
    pub reply_to: Option<i64>,
    pub subject: &'a str,
    /// Who it went to, or came from if `on_received`, for the Reminders list.
    pub to: &'a str,
    /// Answers count from here: when it was sent, or if `on_received` when
    /// the reminder was set.
    pub sent_at: i64,
    pub remind_at: i64,
    /// Only if nobody else wrote in the conversation since `sent_at`, or if
    /// `on_received` the user didn't.
    pub if_no_reply: bool,
    /// The stored email it's about, if it's stored already.
    pub about: Option<i64>,
    /// It's about an email the user received.
    pub on_received: bool,
}

/// What setting or clearing a conversation's reminders did, and all it takes
/// to undo it (`Store::undo_reminder_change`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderChange {
    pub added: Option<i64>,
    pub removed: Vec<RemovedReminder>,
}

/// What `Store::wake_reminders` did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Woken {
    /// The reminders that just came due.
    pub due: Vec<Reminder>,
    /// Some reminder changed, those included: one came due, was answered,
    /// or found its email.
    pub changed: bool,
    /// Accounts to check for new mail now: a reminder's time just came,
    /// and it waits for a sync. Each reminder asks once.
    pub check: Vec<i64>,
}

/// A reminder as it was stored, all of it (`Store::remove_reminder`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedReminder {
    pub id: i64,
    pub account_id: i64,
    message_id: Option<String>,
    reply_to: Option<i64>,
    subject: String,
    to_list: String,
    sent_at: i64,
    pub remind_at: i64,
    if_no_reply: bool,
    state: String,
    message_row: Option<i64>,
    #[serde(default)]
    on_received: bool,
    #[serde(default)]
    due_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reminder {
    pub id: i64,
    pub account_id: i64,
    pub subject: String,
    pub to: String,
    pub remind_at: i64,
    pub if_no_reply: bool,
    /// It came due and waits in the Inbox.
    pub due: bool,
    /// The stored email it's about, once found; it comes back as this.
    pub message: Option<i64>,
    /// It's about an email the user received, from `to`.
    pub on_received: bool,
}

const COLUMNS: &str = "id, account_id, subject, to_list, remind_at, if_no_reply, state = 'due', \
     message_row, on_received";

const REMOVED_COLUMNS: &str = "id, account_id, message_id, reply_to, subject, to_list, sent_at, \
     remind_at, if_no_reply, state, message_row, on_received, due_at";

fn reminder_row(r: &Row) -> Result<Reminder> {
    Ok(Reminder {
        id: r.get(0)?,
        account_id: r.get(1)?,
        subject: r.get(2)?,
        to: r.get(3)?,
        remind_at: r.get(4)?,
        if_no_reply: r.get(5)?,
        due: r.get(6)?,
        message: r.get(7)?,
        on_received: r.get(8)?,
    })
}

fn removed_row(r: &Row) -> Result<RemovedReminder> {
    Ok(RemovedReminder {
        id: r.get(0)?,
        account_id: r.get(1)?,
        message_id: r.get(2)?,
        reply_to: r.get(3)?,
        subject: r.get(4)?,
        to_list: r.get(5)?,
        sent_at: r.get(6)?,
        remind_at: r.get(7)?,
        if_no_reply: r.get(8)?,
        state: r.get(9)?,
        message_row: r.get(10)?,
        on_received: r.get(11)?,
        due_at: r.get(12)?,
    })
}

/// How out-of-office and delivery notices begin their subjects, in the
/// languages Outlook and Gmail mostly send them in.
const AUTOMATIC_SUBJECTS: [&str; 16] = [
    "automatic reply",
    "automatische antwort",
    "automatisch antwoord",
    "réponse automatique",
    "respuesta automática",
    "risposta automatica",
    "resposta automática",
    "autoreply",
    "auto-reply",
    "auto reply",
    "auto:",
    "out of office",
    "undeliverable:",
    "undelivered mail",
    "delivery status notification",
    "mail delivery failed",
];

/// Whether an email is a machine's word that the user's arrived, or didn't:
/// a bounce or an out-of-office notice, which answers nothing.
pub(crate) fn is_automatic(from: &str, subject: &str) -> bool {
    let mailbox = from.split('@').next().unwrap_or_default();
    let subject = subject.trim_start().to_lowercase();
    ["mailer-daemon", "postmaster"]
        .iter()
        .any(|robot| mailbox.eq_ignore_ascii_case(robot))
        || AUTOMATIC_SUBJECTS.iter().any(|s| subject.starts_with(s))
}

/// How forwards begin their subjects, in the languages of the big clients.
const FORWARD_SUBJECTS: [&str; 9] = [
    "fwd:", "fw:", "wg:", "tr:", "rv:", "enc:", "doorst:", "vb:", "vl:",
];

/// Whether an email the user wrote passes another one on, going by its
/// subject: that answers nobody.
pub fn is_forward(subject: &str) -> bool {
    let subject = subject.trim_start().to_lowercase();
    FORWARD_SUBJECTS.iter().any(|s| subject.starts_with(s))
}

/// Whether someone wrote after `since` in answer to the email a reminder is
/// about: in the conversation of stored email `row`, or replying to
/// `message_id`. The user with `by_user`, else anyone but them (none of
/// their accounts). Not drafts, automatic replies, nor the user's forwards.
fn answered(
    conn: &Connection,
    account_id: i64,
    row: Option<i64>,
    message_id: Option<&str>,
    since: i64,
    by_user: bool,
) -> Result<bool> {
    // `message_keys` has each email's own Message-ID and those it answers
    // as `<id>topic`: '?' sorts right after '>', so the range is all of an
    // id's, whatever the topic (an out-of-office notice has its own).
    let mut stmt = conn.prepare_cached(
        "SELECT from_address, subject FROM messages
         WHERE id IN (SELECT id FROM messages WHERE account_id = ?1 AND conversation =
                          (SELECT conversation FROM messages WHERE id = ?2)
                      UNION SELECT message_id FROM message_keys
                      WHERE account_id = ?1 AND key >= '<' || ?3 || '>' AND key < '<' || ?3 || '?')
           AND date > ?4 AND auto_reply = 0
           AND (from_address IN (SELECT email FROM accounts)) = ?5
           AND NOT EXISTS (SELECT 1 FROM draft_uploads d WHERE d.message_id = messages.id)
           AND NOT EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                           WHERE fm.message_id = messages.id AND f.role = 'drafts')",
    )?;
    let mut rows = stmt.query(params![account_id, row, message_id, since, by_user])?;
    while let Some(r) = rows.next()? {
        let (from, subject): (String, String) = (r.get(0)?, r.get(1)?);
        if !is_automatic(&from, &subject) && !(by_user && is_forward(&subject)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn add_reminder_in(conn: &Connection, new: &NewReminder) -> Result<i64> {
    conn.execute(
        "INSERT INTO reminders (account_id, message_id, reply_to, subject, to_list, sent_at,
             remind_at, if_no_reply, message_row, on_received)
         VALUES (?1, ?2, (SELECT id FROM messages WHERE id = ?3), ?4, ?5, ?6, ?7, ?8,
                 (SELECT id FROM messages WHERE id = ?9), ?10)",
        params![
            new.account_id,
            new.message_id.map(|id| id.trim_matches(['<', '>'])),
            new.reply_to,
            new.subject,
            new.to,
            new.sent_at,
            new.remind_at,
            new.if_no_reply,
            new.about,
            new.on_received,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Takes out the reminders of the conversation stored email `message` is in,
/// to come or in the Inbox.
fn remove_reminders_around(conn: &Connection, message: i64) -> Result<Vec<RemovedReminder>> {
    let removed: Vec<RemovedReminder> = conn
        .prepare_cached(&format!(
            "SELECT {REMOVED_COLUMNS} FROM reminders r
             WHERE r.state IN ('pending', 'due') AND EXISTS (
                 SELECT 1 FROM messages m
                 WHERE (m.id = r.message_row
                        OR (m.account_id = r.account_id
                            AND m.message_id IN (r.message_id, '<' || r.message_id || '>')))
                   AND COALESCE(m.conversation, m.id) =
                       (SELECT COALESCE(conversation, id) FROM messages WHERE id = ?1))
             ORDER BY r.id"
        ))?
        .query_map([message], removed_row)?
        .collect::<Result<_>>()?;
    for r in &removed {
        conn.execute("DELETE FROM reminders WHERE id = ?1", [r.id])?;
    }
    Ok(removed)
}

fn restore_reminder_in(conn: &Connection, r: &RemovedReminder) -> Result<bool> {
    let added = conn.execute(
        "INSERT OR IGNORE INTO reminders (id, account_id, message_id, reply_to, subject,
             to_list, sent_at, remind_at, if_no_reply, state, message_row, on_received, due_at)
         SELECT ?1, ?2, ?3, (SELECT id FROM messages WHERE id = ?4), ?5, ?6, ?7, ?8, ?9,
                ?10, (SELECT id FROM messages WHERE id = ?11), ?12, ?13
         WHERE EXISTS (SELECT 1 FROM accounts WHERE id = ?2)",
        params![
            r.id,
            r.account_id,
            r.message_id,
            r.reply_to,
            r.subject,
            r.to_list,
            r.sent_at,
            r.remind_at,
            r.if_no_reply,
            r.state,
            r.message_row,
            r.on_received,
            r.due_at,
        ],
    )?;
    Ok(added == 1)
}

impl Store {
    pub fn add_reminder(&self, new: &NewReminder) -> Result<i64> {
        add_reminder_in(&self.conn, new)
    }

    /// Sets a reminder on the conversation stored email `message` is in, in
    /// place of any it has. It's about the conversation's newest email: one
    /// the user sent waits for an answer, one they received for theirs.
    /// Returns what it did, for undo; `None` if there's no such email.
    pub fn remind_about(
        &mut self,
        message: i64,
        at: i64,
        if_no_reply: bool,
        now: i64,
    ) -> Result<Option<ReminderChange>> {
        let tx = self.conn.transaction()?;
        type Newest = (
            i64,
            i64,
            Option<String>,
            String,
            String,
            String,
            i64,
            bool,
            String,
        );
        let newest: Option<Newest> = tx
            .query_row(
                "SELECT m.id, m.account_id, m.message_id, m.subject, m.from_name, m.from_address,
                        m.date, m.from_address IN (SELECT email FROM accounts), m.to_list
                 FROM messages asked JOIN messages m
                   ON m.id = asked.id
                      OR (m.account_id = asked.account_id AND m.conversation = asked.conversation
                          AND m.state NOT IN ('deleted', 'blocked')
                          AND NOT EXISTS (SELECT 1 FROM draft_uploads d WHERE d.message_id = m.id)
                          AND NOT EXISTS (SELECT 1 FROM folder_members fm
                                          JOIN folders f ON f.id = fm.folder_id
                                          WHERE fm.message_id = m.id AND f.role = 'drafts'))
                 WHERE asked.id = ?1 ORDER BY m.date DESC, m.id DESC LIMIT 1",
                [message],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, account_id, message_id, subject, name, address, date, own, to)) = newest
        else {
            return Ok(None);
        };
        let who = if own {
            serde_json::from_str::<Vec<String>>(&to)
                .unwrap_or_default()
                .join(", ")
        } else if name.trim().is_empty() {
            address
        } else {
            name
        };
        let removed = remove_reminders_around(&tx, message)?;
        let added = add_reminder_in(
            &tx,
            &NewReminder {
                account_id,
                message_id: message_id.as_deref(),
                reply_to: None,
                subject: subject.trim(),
                to: &who,
                sent_at: if own { date } else { now },
                remind_at: at,
                if_no_reply,
                about: Some(id),
                on_received: !own,
            },
        )?;
        tx.commit()?;
        Ok(Some(ReminderChange {
            added: Some(added),
            removed,
        }))
    }

    /// Takes the reminders off the conversation stored email `message` is
    /// in. Returns what it did, for undo.
    pub fn clear_reminders(&mut self, message: i64) -> Result<ReminderChange> {
        let tx = self.conn.transaction()?;
        let removed = remove_reminders_around(&tx, message)?;
        tx.commit()?;
        Ok(ReminderChange {
            added: None,
            removed,
        })
    }

    /// Undoes `remind_about`, `clear_reminders` or a reminder's removal.
    pub fn undo_reminder_change(&mut self, change: &ReminderChange) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(added) = change.added {
            tx.execute("DELETE FROM reminders WHERE id = ?1", [added])?;
        }
        for r in &change.removed {
            restore_reminder_in(&tx, r)?;
        }
        tx.commit()
    }

    /// The user answered stored email `message`: the reminders to do so are
    /// done with, before the sent copy syncs.
    pub fn end_answered_reminders(&mut self, message: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        for r in remove_reminders_around(&tx, message)? {
            // The rest stay as they were.
            if !(r.on_received && r.if_no_reply) {
                restore_reminder_in(&tx, &r)?;
            }
        }
        tx.commit()
    }

    /// Reminders still to come and those waiting in the Inbox, soonest first.
    pub fn reminders(&self) -> Result<Vec<Reminder>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM reminders WHERE state != 'done' ORDER BY remind_at"
        ))?;
        stmt.query_map([], reminder_row)?.collect()
    }

    pub fn reminder(&self, id: i64) -> Result<Option<Reminder>> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM reminders WHERE id = ?1"),
                [id],
                reminder_row,
            )
            .optional()
    }

    /// Moves a reminder to `at` (it's to come again), or with `None`
    /// removes it.
    pub fn set_reminder(&self, id: i64, at: Option<i64>) -> Result<()> {
        match at {
            Some(at) => self.conn.execute(
                "UPDATE reminders SET remind_at = ?2, state = 'pending' WHERE id = ?1",
                params![id, at],
            )?,
            None => self
                .conn
                .execute("DELETE FROM reminders WHERE id = ?1", [id])?,
        };
        Ok(())
    }

    /// Puts a reminder that was due back as it was: undoes moving it.
    pub fn reopen_reminder(&self, id: i64, at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE reminders SET remind_at = ?2, due_at = ?2, state = 'due' WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    /// The sent email a reminder is about: its Message-ID (when known) and
    /// when it was sent. With the account, it tells a reminder from a later
    /// one given the same id.
    pub fn reminder_email(&self, id: i64) -> Result<Option<(Option<String>, i64)>> {
        self.conn
            .query_row(
                "SELECT message_id, sent_at FROM reminders WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    /// Removes a reminder, returning all of it so `restore_reminder` can
    /// put it back.
    pub fn remove_reminder(&mut self, id: i64) -> Result<Option<RemovedReminder>> {
        let tx = self.conn.transaction()?;
        let removed = tx
            .query_row(
                &format!("SELECT {REMOVED_COLUMNS} FROM reminders WHERE id = ?1"),
                [id],
                removed_row,
            )
            .optional()?;
        tx.execute("DELETE FROM reminders WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(removed)
    }

    /// Puts back a reminder `remove_reminder` took out, under its own id;
    /// false if that id is taken again or its account is gone. Emails it
    /// pointed to that are gone since are left out.
    pub fn restore_reminder(&self, r: &RemovedReminder) -> Result<bool> {
        restore_reminder_in(&self.conn, r)
    }

    /// The reminders to come or waiting on stored email `message`: one set
    /// on it when it was sent, or the one it came back as.
    pub fn reminders_on(&self, message: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT r.id FROM reminders r JOIN messages m ON m.id = ?1
             WHERE r.state IN ('pending', 'due')
               AND (r.message_row = m.id
                    OR (r.account_id = m.account_id AND m.message_id IS NOT NULL
                        AND trim(r.message_id, '<>') = trim(m.message_id, '<>')))",
        )?;
        stmt.query_map([message], |r| r.get(0))?.collect()
    }

    /// Done on a reminder in the Inbox, or (`false`) its undo.
    pub fn finish_reminder(&self, id: i64, done: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE reminders SET state = CASE WHEN ?2 THEN 'done' ELSE 'due' END
             WHERE id = ?1 AND state IN ('due', 'done')",
            params![id, done],
        )?;
        Ok(())
    }

    /// Reminders whose time has come, once the account's mail is known to
    /// be current: synced since (`synced`, by account, Unix ms), or
    /// `SYNC_GRACE_MS` after this first saw its time had come. Each comes
    /// due, in the Inbox as the stored email it's about: for one sent with
    /// it the sent one, by its Message-ID, else the one it replied to.
    ///
    /// Ones to come and due ones keep looking for their email if it wasn't
    /// stored yet, and "if no reply" ones go as soon as an answer turns up.
    /// One whose email is in Trash or Blocked by its time ends quietly.
    pub fn wake_reminders(&mut self, now: i64, synced: &HashMap<i64, i64>) -> Result<Woken> {
        struct Live {
            id: i64,
            account_id: i64,
            message_id: Option<String>,
            reply_to: Option<i64>,
            sent_at: i64,
            remind_at: i64,
            if_no_reply: bool,
            due: bool,
            row: Option<i64>,
            on_received: bool,
        }
        let tx = self.conn.transaction()?;
        let live: Vec<Live> = tx
            .prepare_cached(
                "SELECT id, account_id, message_id, reply_to, sent_at, remind_at, if_no_reply,
                        state = 'due', message_row, on_received
                 FROM reminders WHERE state IN ('pending', 'due')",
            )?
            .query_map([], |r| {
                Ok(Live {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    message_id: r.get(2)?,
                    reply_to: r.get(3)?,
                    sent_at: r.get(4)?,
                    remind_at: r.get(5)?,
                    if_no_reply: r.get(6)?,
                    due: r.get(7)?,
                    row: r.get(8)?,
                    on_received: r.get(9)?,
                })
            })?
            .collect::<Result<_>>()?;
        // Forget the wait of those moved or gone.
        self.overdue
            .retain(|&(id, at), _| live.iter().any(|r| r.id == id && r.remind_at == at));
        let mut came_due = Vec::new();
        let mut changed = false;
        let mut check = Vec::new();
        for r in live {
            // Another copy of it than one in Trash, if there is one.
            let by_id: Option<i64> = match &r.message_id {
                Some(message_id) => tx
                    .prepare_cached(
                        "SELECT id FROM messages
                         WHERE account_id = ?1 AND message_id IN (?2, '<' || ?2 || '>')
                         ORDER BY state IN ('deleted', 'blocked'), date LIMIT 1",
                    )?
                    .query_row(params![r.account_id, message_id], |r| r.get(0))
                    .optional()?,
                None => None,
            };
            let row = if r.on_received {
                r.row.or(by_id)
            } else {
                by_id.or(r.row).or(r.reply_to)
            };
            if r.if_no_reply
                && answered(
                    &tx,
                    r.account_id,
                    row,
                    r.message_id.as_deref(),
                    r.sent_at,
                    r.on_received,
                )?
            {
                tx.execute("DELETE FROM reminders WHERE id = ?1", [r.id])?;
                changed = true;
                continue;
            }
            let comes_due = !r.due && now >= r.remind_at && {
                let current = synced
                    .get(&r.account_id)
                    .is_some_and(|&at| at >= r.remind_at);
                let noticed = *self.overdue.entry((r.id, r.remind_at)).or_insert_with(|| {
                    if !current && !check.contains(&r.account_id) {
                        check.push(r.account_id);
                    }
                    now
                });
                current || now >= noticed + SYNC_GRACE_MS
            };
            let gone: bool = (r.due || comes_due)
                && tx
                    .prepare_cached(
                        "SELECT state IN ('deleted', 'blocked') FROM messages WHERE id = ?1",
                    )?
                    .query_row([row], |r| r.get(0))
                    .optional()?
                    .unwrap_or(false);
            // Written only when something about it changes: this runs every
            // few seconds.
            if gone {
                tx.execute("UPDATE reminders SET state = 'done' WHERE id = ?1", [r.id])?;
                changed = true;
            } else if comes_due || row != r.row {
                tx.execute(
                    "UPDATE reminders SET state = CASE WHEN ?3 THEN 'due' ELSE state END,
                         due_at = CASE WHEN ?3 THEN ?4 ELSE due_at END,
                         message_row = ?2 WHERE id = ?1",
                    params![r.id, row, comes_due, now],
                )?;
                changed = true;
                if comes_due {
                    came_due.push(r.id);
                }
            }
        }
        tx.commit()?;
        let due = came_due
            .into_iter()
            .filter_map(|id| self.reminder(id).transpose())
            .collect::<Result<_>>()?;
        Ok(Woken {
            due,
            changed,
            check,
        })
    }

    /// A due reminder ends when the user moves its email, but for into the
    /// Inbox: it's dealt with, or put off some other way.
    pub(crate) fn end_reminders_of(conn: &Connection, message: i64) -> Result<()> {
        conn.execute(
            "UPDATE reminders SET state = 'done'
             WHERE message_row = ?1 AND state = 'due'
               AND (SELECT state FROM messages WHERE id = ?1) != 'inbox'",
            [message],
        )?;
        Ok(())
    }
}
