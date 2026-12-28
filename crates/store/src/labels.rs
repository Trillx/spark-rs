//! The user's own labels: any number on an email, beside the one Auto-Label
//! (`automation`) it may have. The user puts them on by hand, a rule does
//! (`rules`), or AI does, going by the label's description. Gmail keeps them
//! as labels and Outlook as categories, through `label_pushes`.
//!
//! What's put on or taken off there comes back as syncs see it (`observe`):
//! a server's name that is one of the user's labels, ignoring case, is that
//! label. A server never makes a label of its own here.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::automation::{AutoLabel, after_failure};
use crate::rules::{GRACE_MS, INBOX_MAIL, newest_message};
use crate::{AccountKind, Batch, Result, Store, refused};

/// Version 33. Safe to run again over itself.
pub(crate) const SCHEMA_LABELS: &str = "
CREATE TABLE IF NOT EXISTS labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    color TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    -- When AI began putting it on new mail (Unix ms); NULL: it doesn't.
    ai_since INTEGER,
    -- The newest message stored then: see `takes`.
    ai_after INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- `taken_off`: the user took it off, so nothing puts it back by itself.
CREATE TABLE IF NOT EXISTS message_labels (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    taken_off INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (message_id, label_id)
);
CREATE INDEX IF NOT EXISTS message_labels_label ON message_labels(label_id);

-- Mail AI was asked about for the labels it puts on. Apart from
-- `automation_checked`, as Auto-Labels can be on or off beside them. A
-- failed look leaves checked_at NULL until retry_at, a few times at most.
CREATE TABLE IF NOT EXISTS label_checked (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    checked_at INTEGER,
    failures INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER
);
";

/// One of the user's labels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub id: i64,
    #[serde(flatten)]
    pub draft: LabelDraft,
}

/// What the user chooses about a label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelDraft {
    /// Its name here and on the servers.
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
    /// What mail it's for, in the user's words: AI goes by it.
    #[serde(default)]
    pub description: String,
    /// AI puts it on new mail that fits the description.
    #[serde(default)]
    pub ai: bool,
}

/// A label AI is asked about: what the request says of it, to tell when
/// the answer comes whether it's still the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiLabel {
    pub id: i64,
    pub name: String,
    pub description: String,
}

/// What syncs changed of the labels on mail since it was last asked for
/// (`Store::take_label_news`): written in the sync's own transactions, so
/// it's undone with them, and gone with the connection.
pub(crate) const LABEL_NEWS: &str = "
CREATE TEMP TABLE label_news (message_id INTEGER NOT NULL, put_on INTEGER NOT NULL);
";

/// The longest name taken, in characters: it has to fit a list row, and
/// stays well inside what Gmail (225) and Outlook (255) take.
const LONGEST_NAME: usize = 50;

/// Names no label can have, in lower case. Gmail keeps the first ones for
/// itself; the rest are how mail apps, this one too, tell a server's own
/// folders by name, and on Gmail a label is a folder.
const RESERVED: [&str; 29] = [
    "inbox",
    "sent",
    "sent mail",
    "drafts",
    "draft",
    "spam",
    "trash",
    "bin",
    "starred",
    "important",
    "all mail",
    "chats",
    "snoozed",
    "scheduled",
    "unread",
    "muted",
    "outbox",
    "blocked",
    "junk",
    "junk e-mail",
    "junk email",
    "bulk mail",
    "sent items",
    "sent messages",
    "archive",
    "archives",
    "deleted",
    "deleted items",
    "deleted messages",
];

/// What a change of labels touched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Relabeled {
    /// The emails whose labels changed.
    pub messages: Vec<i64>,
    /// The accounts whose servers have something to hear of it.
    pub accounts: Vec<i64>,
}

/// A label as saved (`Store::save_label`), and what saving it did to mail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLabel {
    pub label: Label,
    pub changed: Relabeled,
}

/// What syncs changed of the labels on an account's mail
/// (`Store::take_label_news`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelNews {
    /// How many emails had a label put on or taken off elsewhere.
    pub changed: usize,
    /// Those of them that got one just now, for rules to go by: not mail
    /// that had it when syncs first read the label, or as it was stored.
    pub put_on: Vec<i64>,
}

impl Store {
    /// The user's labels, in the order they were made.
    pub fn labels(&self) -> Result<Vec<Label>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, name, color, description, ai_since IS NOT NULL FROM labels ORDER BY id",
        )?;
        stmt.query_map([], label_row)?.collect()
    }

    /// The names of the labels account `account_id`'s server can have on
    /// mail, for its syncs: with none (no labels made, or a server without
    /// any), it needn't be asked for them.
    pub fn label_names(&self, account_id: i64) -> Result<Vec<String>> {
        self.conn
            .prepare_cached(
                "SELECT name FROM labels
                 WHERE EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND kind != 'imap')
                 ORDER BY id",
            )?
            .query_map([account_id], |r| r.get(0))?
            .collect()
    }

    /// When AI began putting label `id` on new mail (Unix ms), if it does.
    pub fn label_ai_since(&self, id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT ai_since FROM labels WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    /// Makes a label (`id` `None`) or changes one, at `now`. With a new
    /// name, the servers' copies follow: the old name comes off its mail and
    /// the new one goes on. Mail the Gmail label of that name already holds
    /// here has it at once (`adopt`).
    pub fn save_label(
        &mut self,
        id: Option<i64>,
        draft: &LabelDraft,
        now: i64,
    ) -> Result<SavedLabel> {
        let name = draft.name.trim();
        let color = draft.color.trim().to_ascii_lowercase();
        let tx = self.conn.transaction()?;
        check_name(&tx, id, name)?;
        if !is_color(&color) {
            return Err(refused("Choose a color for the label."));
        }
        let description = draft.description.trim();
        let newest = newest_message(&tx)?;
        let mut changed = Relabeled::default();
        let (id, renamed) = match id {
            Some(id) => {
                let before: Option<String> = tx
                    .query_row("SELECT name FROM labels WHERE id = ?1", [id], |r| r.get(0))
                    .optional()?;
                let Some(before) = before else {
                    return Err(refused("That label was deleted."));
                };
                tx.execute(
                    "UPDATE labels SET name = ?2, color = ?3, description = ?4,
                        ai_since = CASE WHEN ?5 THEN COALESCE(ai_since, ?6) END,
                        ai_after = CASE WHEN ai_since IS NULL THEN ?7 ELSE ai_after END
                     WHERE id = ?1",
                    params![id, name, color, description, draft.ai, now, newest],
                )?;
                if folded(&before) == folded(name) {
                    // Servers don't tell names by case, so taking the old
                    // one off would take the new one with it: what's queued
                    // takes the new spelling, and nothing else changes.
                    tx.execute(
                        "UPDATE OR REPLACE label_pushes SET name = ?2 WHERE name = ?1",
                        params![before, name],
                    )?;
                    (id, false)
                } else {
                    let (_, accounts) = queue_labeled(&tx, id, &before, Some(name))?;
                    changed.accounts = accounts;
                    (id, true)
                }
            }
            None => {
                tx.execute(
                    "INSERT INTO labels (name, color, description, ai_since, ai_after, created_at)
                     VALUES (?1, ?2, ?3, CASE WHEN ?4 THEN ?5 END, ?6, ?5)",
                    params![name, color, description, draft.ai, now, newest],
                )?;
                (tx.last_insert_rowid(), true)
            }
        };
        if renamed {
            changed.messages = adopt(&tx, id, name)?;
        }
        let label = tx.query_row(
            "SELECT id, name, color, description, ai_since IS NOT NULL FROM labels WHERE id = ?1",
            [id],
            label_row,
        )?;
        tx.commit()?;
        Ok(SavedLabel { label, changed })
    }

    /// Deletes a label, taking it off its mail, here and on the servers.
    /// One deleted already is left at that.
    pub fn delete_label(&mut self, id: i64) -> Result<Relabeled> {
        let tx = self.conn.transaction()?;
        let name: Option<String> = tx
            .query_row("SELECT name FROM labels WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        let Some(name) = name else {
            return Ok(Relabeled::default());
        };
        let (messages, accounts) = queue_labeled(&tx, id, &name, None)?;
        // Its `message_labels` go with it.
        tx.execute("DELETE FROM labels WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(Relabeled { messages, accounts })
    }

    /// Puts label `label` on these emails, or takes it off, as the user
    /// chose: once they take it off, nothing but the user puts it back
    /// (`add_label_automatically`). Emails gone meanwhile are passed over,
    /// as are those that have it, or don't, already.
    pub fn set_label(&mut self, messages: &[i64], label: i64, on: bool) -> Result<Relabeled> {
        let tx = self.conn.transaction()?;
        let name: Option<String> = tx
            .query_row("SELECT name FROM labels WHERE id = ?1", [label], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(name) = name else {
            return Err(refused("That label was deleted."));
        };
        let mut changed = Relabeled::default();
        let mut accounts = BTreeSet::new();
        for &id in messages {
            let Some(account) = pushes_to(&tx, id)? else {
                continue;
            };
            if (state_of(&tx, id, label)? == Some(false)) == on {
                continue;
            }
            put(&tx, id, label, on)?;
            changed.messages.push(id);
            if let Pushes::To(account) = account {
                queue(&tx, id, &name, on)?;
                accounts.insert(account);
            }
        }
        tx.commit()?;
        changed.accounts = accounts.into_iter().collect();
        Ok(changed)
    }

    /// Puts label `label` on email `message` for a rule or AI, unless the
    /// user took it off that email. Returns whether it went on: not if it
    /// was on already, or the email or the label is gone.
    pub fn add_label_automatically(&self, message: i64, label: i64) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        let added = add_automatically(&tx, message, label)?;
        tx.commit()?;
        Ok(added)
    }

    /// Whether AI puts any label on new mail.
    pub fn has_ai_labels(&self) -> Result<bool> {
        self.conn
            .prepare_cached(&format!(
                "SELECT EXISTS (SELECT 1 FROM labels l WHERE {BY_AI})"
            ))?
            .query_row([], |r| r.get(0))
    }

    /// The labels to ask AI about for emails `ids`, in the order they were
    /// made: those that take mail as new as one of them.
    pub fn labels_to_ask(&self, ids: &[i64]) -> Result<Vec<AiLabel>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT l.id, l.name, l.description FROM labels l, messages m
             WHERE m.id = ?1 AND {}",
            takes()
        ))?;
        let mut labels: BTreeMap<i64, AiLabel> = BTreeMap::new();
        for id in ids {
            let rows = stmt.query_map([id], |r| {
                Ok(AiLabel {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                })
            })?;
            for label in rows {
                let label = label?;
                labels.insert(label.id, label);
            }
        }
        Ok(labels.into_values().collect())
    }

    /// Records that AI was asked about email `id` for the labels `asked`,
    /// and puts on those it said fit (`fits`, by id): only labels it was
    /// asked about, which still take the email, which is still in the
    /// Inbox. None the user took off it goes back on. Asked and recorded
    /// already, it stays as it is.
    ///
    /// Nothing is recorded, so the email is asked about again, if one of
    /// the labels says something else by now, as the answer was about what
    /// it said before; nor if its sender is held in the Gatekeeper, until
    /// they're accepted. Returns whether a label went on.
    pub fn record_labels(
        &mut self,
        id: i64,
        asked: &[AiLabel],
        fits: &[i64],
        now: i64,
    ) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let checked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM label_checked
                            WHERE message_id = ?1 AND checked_at IS NOT NULL)",
            [id],
            |r| r.get(0),
        )?;
        let held: Option<bool> = tx
            .query_row("SELECT screening FROM messages WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if checked || held != Some(false) {
            return Ok(false);
        }
        let mut fitting = Vec::new();
        for label in asked {
            let current: Option<(String, String)> = tx
                .prepare_cached(&format!(
                    "SELECT l.name, l.description FROM labels l, messages m
                     WHERE l.id = ?1 AND m.id = ?2 AND {}",
                    takes()
                ))?
                .query_row([label.id, id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match current {
                Some((name, description))
                    if name != label.name || description != label.description =>
                {
                    return Ok(false);
                }
                Some(_) if fits.contains(&label.id) => fitting.push(label.id),
                // It doesn't fit, or it was deleted or AI turned off for it.
                _ => {}
            }
        }
        let in_inbox: bool = tx.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM messages m WHERE m.id = ?1 AND {INBOX_MAIL})"),
            [id],
            |r| r.get(0),
        )?;
        let mut added = false;
        if in_inbox {
            for label in fitting {
                added |= add_automatically(&tx, id, label)?;
            }
        }
        tx.execute(
            "INSERT INTO label_checked (message_id, checked_at) VALUES (?1, ?2)
             ON CONFLICT (message_id) DO UPDATE SET checked_at = excluded.checked_at,
                 retry_at = NULL",
            [id, now],
        )?;
        tx.commit()?;
        Ok(added)
    }

    /// Asking AI about the labels of email `id` failed: it's tried again
    /// later, as often as Auto-Labels tries (`record_check_failed`).
    pub fn record_labels_failed(&self, id: i64, now: i64) -> Result<()> {
        let failures: i64 = self
            .conn
            .query_row(
                "SELECT failures FROM label_checked WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0)
            + 1;
        let (checked_at, retry_at) = after_failure(failures, now);
        self.conn.execute(
            "INSERT INTO label_checked (message_id, checked_at, failures, retry_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (message_id) DO UPDATE SET checked_at = excluded.checked_at,
                 failures = excluded.failures, retry_at = excluded.retry_at
             WHERE label_checked.checked_at IS NULL",
            params![id, checked_at, failures, retry_at],
        )?;
        Ok(())
    }

    /// The Gmail folders that are one of the user's labels: the label's id
    /// by the folder's. On Gmail a label is a mailbox too.
    pub fn label_folders(&self) -> Result<HashMap<i64, i64>> {
        let names = names(&self.conn)?;
        if names.is_empty() {
            return Ok(HashMap::new());
        }
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT f.id, f.name FROM folders f JOIN accounts a ON a.id = f.account_id
             WHERE {LABEL_MAILBOX}"
        ))?;
        let folders = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let mut found = HashMap::new();
        for folder in folders {
            let (id, name) = folder?;
            if let Some(label) = named(&names, &name) {
                found.insert(id, label);
            }
        }
        Ok(found)
    }

    /// Whether mailbox `mailbox` of email `id`'s account is one of the
    /// user's labels on Gmail. Moving mail out of it would take the label off.
    pub fn is_label_mailbox(&self, id: i64, mailbox: &str) -> Result<bool> {
        let account: Option<i64> = self
            .conn
            .prepare_cached("SELECT account_id FROM messages WHERE id = ?1")?
            .query_row([id], |r| r.get(0))
            .optional()?;
        match account {
            Some(account) => in_label(&self.conn, account, mailbox),
            None => Ok(false),
        }
    }

    /// Emails `ids` left the mailbox of folder `folder_id`. If that's one of
    /// the user's labels on Gmail, the label was taken off them there, unless
    /// a change of it here is still queued. Mail in Trash is in no label's
    /// mailbox, and keeps its labels. Returns how many had it taken off.
    pub fn left_label_mailbox(&mut self, folder_id: i64, ids: &[i64]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let Some(label) = label_of_folder(&tx, folder_id)? else {
            return Ok(0);
        };
        let labels = names(&tx)?;
        let mut taken_off = 0;
        for &id in ids {
            tx.execute(
                "UPDATE messages SET mailbox = NULL, uid = NULL
                 WHERE id = ?1 AND mailbox = (SELECT remote_id FROM folders WHERE id = ?2)",
                [id, folder_id],
            )?;
            let trashed: Option<bool> = tx
                .query_row(
                    "SELECT remote_place = 'trash' FROM messages WHERE id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if trashed != Some(false) || state_of(&tx, id, label)? != Some(false) {
                continue;
            }
            let queued = queued_names(&tx, id)?;
            if queued.iter().any(|n| named(&labels, n) == Some(label)) {
                continue;
            }
            put(&tx, id, label, false)?;
            news(&tx, id, false)?;
            taken_off += 1;
        }
        tx.commit()?;
        Ok(taken_off)
    }

    /// Email `id`'s Gmail label with mailbox `mailbox` came off on the
    /// server, so it isn't in that mailbox any more. If that's where it was
    /// known to be, it's found again by its Message-ID.
    pub fn left_mailbox(&self, id: i64, mailbox: &str) -> Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE messages SET mailbox = NULL, uid = NULL WHERE id = ?1 AND mailbox = ?2",
            )?
            .execute(params![id, mailbox])?;
        Ok(())
    }

    /// What the server says of the labels on email `id` (`observe`).
    pub fn observe_labels(
        &mut self,
        id: i64,
        on_server: &[String],
        first_read: bool,
    ) -> Result<bool> {
        self.batch(|b| b.observe_labels(id, on_server, first_read))
    }

    /// What syncs changed of the labels on account `account_id`'s mail
    /// since this was last asked. Nothing is written when there's none.
    pub fn take_label_news(&self, account_id: i64) -> Result<LabelNews> {
        let news: Vec<(i64, bool)> = self
            .conn
            .prepare_cached(
                "SELECT n.message_id, MAX(n.put_on) FROM temp.label_news n
                 CROSS JOIN messages m ON m.id = n.message_id
                 WHERE m.account_id = ?1 GROUP BY n.message_id",
            )?
            .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        for (id, _) in &news {
            self.conn
                .prepare_cached("DELETE FROM temp.label_news WHERE message_id = ?1")?
                .execute([id])?;
        }
        Ok(LabelNews {
            changed: news.len(),
            put_on: news
                .into_iter()
                .filter_map(|(id, put_on)| put_on.then_some(id))
                .collect(),
        })
    }
}

impl Batch<'_> {
    /// `Store::observe_labels`, in the batch.
    pub fn observe_labels(&self, id: i64, on_server: &[String], first_read: bool) -> Result<bool> {
        observe(self.conn, id, on_server, first_read)
    }

    /// `observe_labels` for the email at `uid` in an IMAP mailbox, if it's
    /// stored.
    pub fn observe_labels_at(
        &self,
        account_id: i64,
        mailbox: &str,
        uid: u32,
        on_server: &[String],
        first_read: bool,
    ) -> Result<bool> {
        let id: Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT id FROM messages WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3",
            )?
            .query_row(params![account_id, mailbox, uid], |r| r.get(0))
            .optional()?;
        match id {
            Some(id) => observe(self.conn, id, on_server, first_read),
            None => Ok(false),
        }
    }

    /// `observe_labels` for the email with Graph id `remote_id`, if it's
    /// stored.
    pub fn observe_labels_of(
        &self,
        account_id: i64,
        remote_id: &str,
        on_server: &[String],
        first_read: bool,
    ) -> Result<bool> {
        let id: Option<i64> = self
            .conn
            .prepare_cached("SELECT id FROM messages WHERE account_id = ?1 AND remote_id = ?2")?
            .query_row(params![account_id, remote_id], |r| r.get(0))
            .optional()?;
        match id {
            Some(id) => observe(self.conn, id, on_server, first_read),
            None => Ok(false),
        }
    }
}

/// A folder `f` of account `a` that can be a label's mailbox: one of the
/// user's own at the top of Gmail's list. A name with "/" is nested, or one
/// of Gmail's ("[Gmail]/Important", in the user's language).
const LABEL_MAILBOX: &str =
    "a.kind = 'gmail' AND f.role IS NULL AND f.selectable = 1 AND instr(f.remote_id, '/') = 0";

/// The user's label folder `folder_id` is on Gmail, if it is one.
pub(crate) fn label_of_folder(conn: &Connection, folder_id: i64) -> Result<Option<i64>> {
    let name: Option<String> = conn
        .prepare_cached(&format!(
            "SELECT f.name FROM folders f JOIN accounts a ON a.id = f.account_id
             WHERE f.id = ?1 AND {LABEL_MAILBOX}"
        ))?
        .query_row([folder_id], |r| r.get(0))
        .optional()?;
    match name {
        Some(name) => Ok(named(&names(conn)?, &name)),
        None => Ok(None),
    }
}

/// Whether mailbox `mailbox` of an account is one of the user's labels.
pub(crate) fn in_label(conn: &Connection, account_id: i64, mailbox: &str) -> Result<bool> {
    let folder: Option<i64> = conn
        .prepare_cached("SELECT id FROM folders WHERE account_id = ?1 AND remote_id = ?2")?
        .query_row(params![account_id, mailbox], |r| r.get(0))
        .optional()?;
    match folder {
        Some(folder) => Ok(label_of_folder(conn, folder)?.is_some()),
        None => Ok(false),
    }
}

/// SQL: AI puts label `l` on mail. Without a description it has nothing to
/// go by.
const BY_AI: &str = "l.ai_since IS NOT NULL AND l.description != ''";

/// SQL: AI may put label `l` on email `m`, going by when each came: the
/// email after AI was turned on for the label, or dated just before, as the
/// server's clock and this one differ, but stored since (as rules go by,
/// `GRACE_MS`). Not mail its account had already when it was added.
fn takes() -> String {
    format!(
        "{BY_AI} AND (m.date >= l.ai_since
                      OR (m.date >= l.ai_since - {GRACE_MS} AND m.id > l.ai_after))
         AND m.date >= COALESCE((SELECT since FROM rule_accounts
                                 WHERE account_id = m.account_id), 0)"
    )
}

/// SQL for `to_ask`, from `?1` on. Read from the index rules look for mail
/// by, which holds only the Inbox: nearly all of it was asked about.
fn to_ask_sql() -> String {
    format!(
        "SELECT m.id, m.account_id, m.date FROM messages m INDEXED BY messages_to_sort
         WHERE m.date >= ?1
           AND NOT EXISTS (SELECT 1 FROM label_checked c WHERE c.message_id = m.id
                           AND (c.checked_at IS NOT NULL OR c.retry_at > ?2))
           AND {INBOX_MAIL}
           AND EXISTS (SELECT 1 FROM labels l WHERE {})
         ORDER BY m.date DESC, m.id LIMIT ?3",
        takes()
    )
}

/// Up to `limit` emails AI is to be asked about for the user's labels,
/// newest first, as (id, account, date): Inbox mail from others, past the
/// Gatekeeper, that a label takes, but for what it was asked about already
/// or is to be tried again after `now`. So a label AI is turned on for
/// later has none of the older mail asked about again.
pub(crate) fn to_ask(conn: &Connection, now: i64, limit: usize) -> Result<Vec<(i64, i64, i64)>> {
    let since: Option<i64> = conn
        .prepare_cached(&format!("SELECT MIN(ai_since) FROM labels l WHERE {BY_AI}"))?
        .query_row([], |r| r.get(0))?;
    let Some(since) = since else {
        return Ok(Vec::new());
    };
    conn.prepare_cached(&to_ask_sql())?
        .query_map(params![since - GRACE_MS, now, limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect()
}

/// `Store::add_label_automatically`, in the caller's transaction.
pub(crate) fn add_automatically(conn: &Connection, message: i64, label: i64) -> Result<bool> {
    let name: Option<String> = conn
        .prepare_cached("SELECT name FROM labels WHERE id = ?1")?
        .query_row([label], |r| r.get(0))
        .optional()?;
    let (Some(name), Some(account)) = (name, pushes_to(conn, message)?) else {
        return Ok(false);
    };
    // On already, or taken off by the user.
    if state_of(conn, message, label)?.is_some() {
        return Ok(false);
    }
    put(conn, message, label, true)?;
    if let Pushes::To(_) = account {
        queue(conn, message, &name, true)?;
    }
    Ok(true)
}

/// Undoes `add_automatically`, unless the user took the label off since. A
/// rule or AI may put it on again: the user undid what one did, they didn't
/// take the label off.
pub(crate) fn take_back(conn: &Connection, message: i64, label: i64) -> Result<()> {
    if state_of(conn, message, label)? != Some(false) {
        return Ok(());
    }
    conn.prepare_cached("DELETE FROM message_labels WHERE message_id = ?1 AND label_id = ?2")?
        .execute(params![message, label])?;
    let name: Option<String> = conn
        .prepare_cached("SELECT name FROM labels WHERE id = ?1")?
        .query_row([label], |r| r.get(0))
        .optional()?;
    if let (Some(name), Some(Pushes::To(_))) = (name, pushes_to(conn, message)?) {
        queue(conn, message, &name, false)?;
    }
    Ok(())
}

/// Brings the user's labels on email `id` in line with `on_server`, the
/// names the server has on it: one put on elsewhere goes on, and one taken
/// off elsewhere comes off as if the user took it off here. A label with a
/// change of this side still queued is left be: the server hasn't heard yet.
/// Names that aren't the user's labels are passed over. Nothing is written
/// where they agree. With `first_read`, the labels may have been on for
/// long, which is no news for rules (`LabelNews::put_on`). Returns whether
/// anything changed.
pub(crate) fn observe(
    conn: &Connection,
    id: i64,
    on_server: &[String],
    first_read: bool,
) -> Result<bool> {
    let labels = names(conn)?;
    if labels.is_empty() {
        return Ok(false);
    }
    let there: HashSet<String> = on_server.iter().map(|name| folded(name)).collect();
    let here: HashSet<i64> = conn
        .prepare_cached(
            "SELECT label_id FROM message_labels WHERE message_id = ?1 AND taken_off = 0",
        )?
        .query_map([id], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let differing: Vec<(i64, String)> = labels
        .into_iter()
        .map(|(label, name)| (label, folded(&name)))
        .filter(|(label, name)| there.contains(name) != here.contains(label))
        .collect();
    if differing.is_empty() {
        return Ok(false);
    }
    let queued: HashSet<String> = queued_names(conn, id)?.iter().map(|n| folded(n)).collect();
    let mut changed = false;
    let mut put_on = false;
    for (label, name) in differing.iter().filter(|(_, name)| !queued.contains(name)) {
        let on = there.contains(name);
        put(conn, id, *label, on)?;
        changed = true;
        put_on |= on && !first_read;
    }
    if changed {
        news(conn, id, put_on)?;
    }
    Ok(changed)
}

/// Notes that a sync changed email `id`'s labels (`take_label_news`).
fn news(conn: &Connection, id: i64, put_on: bool) -> Result<()> {
    conn.prepare_cached("INSERT INTO temp.label_news (message_id, put_on) VALUES (?1, ?2)")?
        .execute(params![id, put_on])?;
    Ok(())
}

/// A label's name as names are compared, here and with servers.
fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The labels' ids and names, in the order they were made.
fn names(conn: &Connection) -> Result<Vec<(i64, String)>> {
    conn.prepare_cached("SELECT id, name FROM labels ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

/// Which of `labels` is called `name`.
fn named(labels: &[(i64, String)], name: &str) -> Option<i64> {
    let name = folded(name);
    labels
        .iter()
        .find(|(_, label)| folded(label) == name)
        .map(|(id, _)| *id)
}

/// Whether the user can call label `id` (`None`: a new one) `name`, or why
/// not. It's the label's name on every server too, so what one of them
/// would refuse, or take to mean something else, isn't taken at all:
///
/// - Gmail nests at "/": "Work/Clients" is a label in "Work" there, and one
///   flat name here and in Outlook.
/// - Outlook on Windows separates categories with "," or ";", and would
///   make two of one.
/// - `"`, `\`, `*` and `%` are IMAP's own in mailbox names.
/// - Gmail's internal labels start with "^".
pub(crate) fn check_name(conn: &Connection, id: Option<i64>, name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(refused("Give the label a name."));
    }
    if name.chars().count() > LONGEST_NAME {
        return Err(refused(&format!(
            "That name is too long. Use {LONGEST_NAME} characters at most."
        )));
    }
    if let Some(c) = name.chars().find(|c| "/,;\"\\*%".contains(*c)) {
        return Err(refused(&format!(
            "A label's name can't have \u{201c}{c}\u{201d} in it: Gmail or Outlook would read it as something else."
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(refused("A label's name has to fit on one line."));
    }
    let lower = folded(name);
    if RESERVED.contains(&lower.as_str())
        || lower.starts_with("[gmail]")
        || lower.starts_with("[google mail]")
        || lower.starts_with('^')
    {
        return Err(refused(&format!(
            "Mail services use the name \u{201c}{name}\u{201d} themselves. Choose another."
        )));
    }
    if let Some(auto) = AutoLabel::ALL.iter().find(|l| folded(l.name()) == lower) {
        return Err(refused(&format!(
            "\u{201c}{}\u{201d} is one of the Auto-Labels. Choose another name.",
            auto.name()
        )));
    }
    let taken = names(conn)?
        .into_iter()
        .find(|(other, taken)| Some(*other) != id && folded(taken) == lower);
    if let Some((_, taken)) = taken {
        return Err(refused(&format!(
            "You already have a label called \u{201c}{taken}\u{201d}."
        )));
    }
    Ok(())
}

/// `#rrggbb`.
fn is_color(color: &str) -> bool {
    color
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Where an email's labels go besides here.
enum Pushes {
    /// To its account's server: Gmail or Microsoft.
    To(i64),
    /// Nowhere: another IMAP server.
    Nowhere,
}

/// Where email `id`'s labels go; `None` if it's gone.
fn pushes_to(conn: &Connection, id: i64) -> Result<Option<Pushes>> {
    conn.prepare_cached(
        "SELECT a.id, a.kind FROM messages m JOIN accounts a ON a.id = m.account_id
         WHERE m.id = ?1",
    )?
    .query_row([id], |r| {
        Ok(match AccountKind::parse(&r.get::<_, String>(1)?) {
            AccountKind::Imap => Pushes::Nowhere,
            AccountKind::Gmail | AccountKind::Microsoft => Pushes::To(r.get(0)?),
        })
    })
    .optional()
}

/// Whether the user took label `label` off email `id`; `None` if it was
/// never on.
fn state_of(conn: &Connection, id: i64, label: i64) -> Result<Option<bool>> {
    conn.prepare_cached(
        "SELECT taken_off FROM message_labels WHERE message_id = ?1 AND label_id = ?2",
    )?
    .query_row([id, label], |r| r.get(0))
    .optional()
}

fn put(conn: &Connection, id: i64, label: i64, on: bool) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO message_labels (message_id, label_id, taken_off) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id, label_id) DO UPDATE SET taken_off = excluded.taken_off",
    )?
    .execute(params![id, label, !on])?;
    Ok(())
}

/// The names of the labels queued for email `id`'s server copy.
fn queued_names(conn: &Connection, id: i64) -> Result<Vec<String>> {
    conn.prepare_cached("SELECT name FROM label_pushes WHERE message_id = ?1")?
        .query_map([id], |r| r.get(0))?
        .collect()
}

/// Queues `name` to go on or come off email `id`'s server copy, in place of
/// what was queued for it. An add and a remove before a push leave the last
/// of them, not nothing: the first may be on its way to the server by now
/// (`label_pushed` only takes off what it sent). Where it isn't, the server
/// is told what it has already, which changes nothing.
fn queue(conn: &Connection, id: i64, name: &str, adding: bool) -> Result<()> {
    // A deleted label's removal under another spelling is the same label
    // to the server.
    for other in queued_names(conn, id)? {
        if other != name && folded(&other) == folded(name) {
            conn.prepare_cached("DELETE FROM label_pushes WHERE message_id = ?1 AND name = ?2")?
                .execute(params![id, other])?;
        }
    }
    conn.prepare_cached(
        "INSERT INTO label_pushes (message_id, name, adding) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id, name) DO UPDATE SET adding = excluded.adding",
    )?
    .execute(params![id, name, adding])?;
    Ok(())
}

/// Queues label `label`'s old name to come off all the mail it's on, and
/// `new`, if it has a new one, to go on. Returns that mail, and the accounts
/// with something queued.
fn queue_labeled(
    conn: &Connection,
    label: i64,
    old: &str,
    new: Option<&str>,
) -> Result<(Vec<i64>, Vec<i64>)> {
    let labeled: Vec<(i64, i64, String)> = conn
        .prepare(
            "SELECT l.message_id, a.id, a.kind FROM message_labels l
             JOIN messages m ON m.id = l.message_id JOIN accounts a ON a.id = m.account_id
             WHERE l.label_id = ?1 AND l.taken_off = 0 ORDER BY l.message_id",
        )?
        .query_map([label], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_>>()?;
    let mut accounts = BTreeSet::new();
    for (id, account, kind) in &labeled {
        if AccountKind::parse(kind) == AccountKind::Imap {
            continue;
        }
        queue(conn, *id, old, false)?;
        if let Some(new) = new {
            queue(conn, *id, new, true)?;
        }
        accounts.insert(*account);
    }
    Ok((
        labeled.into_iter().map(|(id, ..)| id).collect(),
        accounts.into_iter().collect(),
    ))
}

/// Label `label`, now called `name`, may be a Gmail label the account had
/// already, listed here as a folder. The mail in it has the label, and isn't
/// filed there any more but archived, as it is on Gmail: its label is what
/// lists it from now on. Returns the mail that got the label.
fn adopt(conn: &Connection, label: i64, name: &str) -> Result<Vec<i64>> {
    let folders: Vec<i64> = conn
        .prepare(&format!(
            "SELECT f.id, f.name FROM folders f JOIN accounts a ON a.id = f.account_id
             WHERE {LABEL_MAILBOX}"
        ))?
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?
        .filter_map(|row| match row {
            Ok((id, folder)) => (folded(&folder) == folded(name)).then_some(Ok(id)),
            Err(e) => Some(Err(e)),
        })
        .collect::<Result<_>>()?;
    let mut adopted = Vec::new();
    for folder in folders {
        let members: Vec<i64> = conn
            .prepare("SELECT message_id FROM folder_members WHERE folder_id = ?1")?
            .query_map([folder], |r| r.get(0))?
            .collect::<Result<_>>()?;
        for id in members {
            // One queued to come off, of a deleted label's, is as good as off.
            let queued = queued_names(conn, id)?;
            if state_of(conn, id, label)?.is_none()
                && !queued.iter().any(|q| folded(q) == folded(name))
            {
                put(conn, id, label, true)?;
                adopted.push(id);
            }
        }
        conn.execute(
            "UPDATE messages SET state = 'done', remote_place = 'archive', remote_folder_id = NULL
             WHERE state = 'filed' AND changed_at = 0 AND remote_place = 'folder'
               AND remote_folder_id = ?1",
            [folder],
        )?;
    }
    Ok(adopted)
}

fn label_row(r: &rusqlite::Row) -> Result<Label> {
    Ok(Label {
        id: r.get(0)?,
        draft: LabelDraft {
            name: r.get(1)?,
            color: r.get(2)?,
            description: r.get(3)?,
            ai: r.get(4)?,
        },
    })
}

#[cfg(test)]
mod tests;
