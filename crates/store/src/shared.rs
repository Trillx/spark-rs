//! What only spark-rs knows, kept the same in two copies of the mailbox: the
//! server's and the desktop app's (docs/adr/0001). Mail itself, with what's
//! read, pinned or Done, each of them has from the mail servers. This is the
//! rest: snooze, Set Aside, Priority, muted conversations, reminders, who was
//! accepted or blocked, templates, signatures and answers to invitations.
//!
//! Each such thing is an entry: a key that means the same in both copies, and
//! a value. `HERE` lists the ones this copy has, read from the tables that
//! hold them, so nothing that changes those has to know about any of this.
//! The `shared` table has each entry's last value in both copies together,
//! and `note_shared` compares: what differs, somebody changed here since.
//!
//! The server is in charge. The desktop app sends it what changed there
//! (`shared_ask`), the server keeps what's newer than its own and answers
//! with everything the app hasn't seen (`answer_shared`), and the app takes
//! that (`take_shared`). An entry can be about an email that isn't here yet:
//! it waits, and holds from the moment the email is stored (`arrived`).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{MessageState, Patch, Result, Store, gatekeeper, now_ms, parse_state, set_muted_in};

/// Version 36: the entries, the names of those with none of their own, and
/// finding the few emails they're about without reading the whole mailbox.
pub(crate) const SCHEMA_SHARED: &str = "
CREATE TABLE IF NOT EXISTS shared (
    key TEXT PRIMARY KEY,
    -- Its value in both copies, as JSON; NULL: it's gone, or was undone.
    value TEXT,
    -- When it was last changed (Unix ms): the later change holds.
    at INTEGER NOT NULL,
    -- What this copy had when it last looked.
    here TEXT,
    -- It couldn't be followed here yet.
    waits INTEGER NOT NULL DEFAULT 0,
    -- Changed here, and the server doesn't know yet (the desktop app's).
    unsent INTEGER NOT NULL DEFAULT 0,
    -- The order of changes (the server's).
    rev INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS shared_rev ON shared(rev);
CREATE INDEX IF NOT EXISTS shared_waits ON shared(waits) WHERE waits != 0;
CREATE INDEX IF NOT EXISTS shared_unsent ON shared(unsent) WHERE unsent != 0;

CREATE TABLE IF NOT EXISTS shared_templates (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

CREATE INDEX IF NOT EXISTS messages_parked ON messages(state) WHERE state IN ('snoozed', 'aside');
CREATE INDEX IF NOT EXISTS messages_prioritized ON messages(priority) WHERE priority != 0;
CREATE INDEX IF NOT EXISTS messages_priority_of ON messages(from_address COLLATE NOCASE, priority);
CREATE INDEX IF NOT EXISTS messages_answered ON messages(rsvp) WHERE rsvp IS NOT NULL;
";

/// SQL: what an email of table or alias `m`, of account `a`, is called in
/// both copies: its Message-ID, or the mail server's own id if it has none.
macro_rules! email_name {
    () => {
        "(lower(a.email) || char(10) || COALESCE(trim(m.message_id, '<>'), '#' || m.remote_id))"
    };
}

/// SQL: that `m` has such a name.
macro_rules! named {
    () => {
        "COALESCE(m.message_id, m.remote_id) IS NOT NULL"
    };
}

/// Every entry this copy has now, with when it was made where that's known.
/// The values are JSON.
const HERE: &str = concat!(
    "SELECT 'where' || char(10) || ",
    email_name!(),
    " AS key, MIN(CASE m.state WHEN 'snoozed' THEN json_object('snoozed', m.snoozed_until)
                               ELSE json_object('aside', m.aside_at) END) AS value, 0 AS made
     FROM messages m JOIN accounts a ON a.id = m.account_id
     WHERE m.state IN ('snoozed', 'aside') AND ",
    named!(),
    " GROUP BY 1

     -- Not mail that's Priority, or isn't, as all of its sender's is.
     UNION ALL SELECT 'priority' || char(10) || ",
    email_name!(),
    ", 'true', 0
     FROM messages m JOIN accounts a ON a.id = m.account_id
     WHERE m.priority != 0 AND ",
    named!(),
    " AND NOT EXISTS (SELECT 1 FROM priority_senders p WHERE p.address = m.from_address)
     GROUP BY 1
     UNION ALL SELECT 'priority' || char(10) || ",
    email_name!(),
    ", 'false', 0
     FROM priority_senders p
     CROSS JOIN messages m ON m.from_address = p.address COLLATE NOCASE AND m.priority = 0
     JOIN accounts a ON a.id = m.account_id
     WHERE ",
    named!(),
    " GROUP BY 1

     UNION ALL SELECT 'muted' || char(10) || ",
    email_name!(),
    ", 'true', 0
     FROM muted u CROSS JOIN accounts a
     CROSS JOIN messages m ON m.account_id = a.id AND m.conversation = u.conversation
     WHERE ",
    named!(),
    " GROUP BY 1

     UNION ALL SELECT 'rsvp' || char(10) || ",
    email_name!(),
    ", json_quote(MIN(m.rsvp)), 0
     FROM messages m JOIN accounts a ON a.id = m.account_id
     WHERE m.rsvp IS NOT NULL AND ",
    named!(),
    " GROUP BY 1

     UNION ALL SELECT 'sender' || char(10) || lower(address), json_quote(status), decided_at
     FROM gatekeeper_senders
     UNION ALL SELECT 'domain' || char(10) || lower(domain), json_quote(status), decided_at
     FROM gatekeeper_domains
     UNION ALL SELECT 'gatekeeper', json_quote(value), 0
     FROM settings WHERE key = 'gatekeeperMode'
     UNION ALL SELECT 'prioritySender' || char(10) || lower(address), 'true', 0
     FROM priority_senders
     UNION ALL SELECT 'category' || char(10) || lower(address), json_quote(category), 0
     FROM sender_categories
     UNION ALL SELECT 'neverSuggest' || char(10) || lower(address), 'true', 0
     FROM contact_exceptions

     -- When it's sent, or was set, tells one reminder from another.
     UNION ALL SELECT 'reminder' || char(10) || lower(a.email) || char(10)
                      || COALESCE(r.message_id, '') || char(10) || r.sent_at,
         MIN(json_object('subject', r.subject, 'to', r.to_list, 'at', r.remind_at,
             'ifNoReply', json(iif(r.if_no_reply, 'true', 'false')),
             'onReceived', json(iif(r.on_received, 'true', 'false')),
             'done', json(iif(r.state = 'done', 'true', 'false')),
             'replyTo', (SELECT COALESCE(trim(m.message_id, '<>'), '#' || m.remote_id)
                         FROM messages m WHERE m.id = r.reply_to))),
         CASE r.state WHEN 'done' THEN COALESCE(r.due_at, r.remind_at) ELSE 0 END
     FROM reminders r JOIN accounts a ON a.id = r.account_id
     GROUP BY 1

     UNION ALL SELECT 'template' || char(10) || n.name,
         json_object('name', t.name, 'subject', t.subject, 'html', t.html, 'text', t.text,
             'position', t.position), 0
     FROM templates t JOIN shared_templates n ON n.id = t.id

     -- When it was made tells one signature from another.
     UNION ALL SELECT 'signature' || char(10) || created_at,
         MIN(json_object('html', html, 'text', text)), created_at
     FROM signatures GROUP BY 1
     UNION ALL SELECT 'signatureDefault' || char(10) || lower(d.mailbox),
         json_object('signature', s.created_at), 0
     FROM signature_defaults d LEFT JOIN signatures s ON s.id = d.signature_id
     UNION ALL SELECT 'signatureUsed' || char(10) || lower(u.mailbox),
         json_object('signature', s.created_at, 'at', u.used_at), u.used_at
     FROM signature_usage u JOIN signatures s ON s.id = u.signature_id"
);

/// The kinds of entries, by how their keys begin, in the order they're
/// followed in: what others depend on comes first.
const KINDS: [&str; 15] = [
    "gatekeeper",
    "domain",
    "sender",
    "prioritySender",
    "category",
    "neverSuggest",
    "signature",
    "signatureDefault",
    "signatureUsed",
    "template",
    "muted",
    "priority",
    "where",
    "rsvp",
    "reminder",
];

/// When entries that were there before the copies met count as made, unless
/// it's known: before every change since, and the desktop app's after the
/// server's, whose copy of the mailbox is the older one.
const SERVERS_FIRST: i64 = 1;
const APPS_FIRST: i64 = 2;

/// How long an entry is kept that's undone, or about an email neither copy
/// has: so long a computer can be away and still hear of it.
const KEEP_MS: i64 = 180 * 24 * 3600 * 1000;

/// Entries in one message: the first ones have the whole mailbox's.
const PAGE: usize = 2_000;
/// And about how much text, for signatures have pictures in them.
const PAGE_BYTES: usize = 4 << 20;

const COPY_KEY: &str = "sharedCopy";
const SERVER_KEY: &str = "sharedServer";

/// An entry as it was last changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    key: String,
    at: i64,
    /// JSON, as text: what one version of spark-rs doesn't know of it
    /// comes through whole. `None`: it's gone.
    value: Option<String>,
}

/// What the desktop app asks the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The mailbox it synced with last. Another one there starts over.
    copy: Option<String>,
    /// How much it has seen of that one's changes.
    since: i64,
    changes: Vec<Shared>,
}

impl Ask {
    /// It has nothing to say, only wants to hear.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// What the server answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    copy: String,
    /// Where the app has got with these.
    upto: i64,
    /// There are more, to ask for at once.
    pub more: bool,
    changes: Vec<Shared>,
}

impl Answer {
    /// Nothing the app didn't know.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// The mailbox the desktop app syncs with, and how far it got.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    copy: Option<String>,
    since: i64,
}

/// What following an entry came to.
#[derive(PartialEq, Eq)]
enum Followed {
    Yes,
    /// What it's about isn't here, or isn't where it was there.
    NotYet,
}
use Followed::{NotYet, Yes};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedReminder {
    subject: String,
    to: String,
    at: i64,
    if_no_reply: bool,
    on_received: bool,
    done: bool,
    reply_to: Option<String>,
}

#[derive(Deserialize)]
struct SharedTemplate {
    name: String,
    subject: String,
    html: String,
    text: String,
    position: i64,
}

#[derive(Deserialize)]
struct SharedSignature {
    html: String,
    text: String,
}

#[derive(Deserialize)]
struct SignatureOf {
    /// When it was made; `None` is no signature.
    signature: Option<i64>,
    #[serde(default)]
    at: i64,
}

/// Where the user put an email that's still in the mail server's inbox.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Where {
    Snoozed(Option<i64>),
    Aside(Option<i64>),
    /// Out of the inbox: the mail server tells the other copy where to.
    Moved,
}

const MOVED: &str = "\"moved\"";

impl Store {
    /// A number that changes whenever anything is written to the mailbox,
    /// and then `note_shared` is worth calling.
    pub fn stamp(&self) -> Result<(i64, u64)> {
        let elsewhere = self
            .conn
            .prepare_cached("PRAGMA data_version")?
            .query_row([], |r| r.get(0))?;
        Ok((elsewhere, self.conn.total_changes()))
    }

    /// Whether this copy shares with another one.
    pub fn is_shared(&self) -> Result<bool> {
        Ok(setting(&self.conn, COPY_KEY)?.is_some() || setting(&self.conn, SERVER_KEY)?.is_some())
    }

    /// Notes what the user changed here since the last time, for the other
    /// copy, and follows what waited, if it can by now. Returns whether it
    /// followed any.
    pub fn note_shared(&mut self, now: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        note(&tx, now, APPS_FIRST)?;
        let followed = follow(&tx, now)?;
        tx.commit()?;
        Ok(followed)
    }

    /// Whether the desktop app has something to tell the server.
    pub fn has_unsent_shared(&self) -> Result<bool> {
        self.conn
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM shared WHERE unsent != 0)")?
            .query_row([], |r| r.get(0))
    }

    /// The last of the server's changes: it grows with each.
    pub fn shared_rev(&self) -> Result<i64> {
        last_rev(&self.conn)
    }

    /// What the desktop app has to tell the server, if anything, and how much
    /// it knows of the server's.
    pub fn shared_ask(&self) -> Result<Ask> {
        let known = known(&self.conn)?;
        let changes = page(
            &self.conn,
            "SELECT key, at, value, 0 FROM shared WHERE unsent != 0 ORDER BY rev",
            0,
        )?;
        Ok(Ask {
            copy: known.copy,
            since: known.since,
            changes: changes.entries,
        })
    }

    /// The server's part: takes what the desktop app changed, unless it
    /// changed here later, and says what the app doesn't know.
    pub fn answer_shared(&mut self, ask: &Ask, now: i64) -> Result<Answer> {
        let tx = self.conn.transaction()?;
        // Knowing more than there is, the app met this mailbox before it was
        // put back from a backup: they start over.
        let put_back = ask.since > last_rev(&tx)?;
        let copy = match setting(&tx, COPY_KEY)?.filter(|_| !put_back) {
            Some(copy) => copy,
            None => {
                let copy: String =
                    tx.query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?;
                set_setting(&tx, COPY_KEY, &copy)?;
                copy
            }
        };
        note(&tx, now, SERVERS_FIRST)?;
        let since = match ask.copy.as_ref() == Some(&copy) {
            true => ask.since,
            false => 0,
        };
        let mut refused = Vec::new();
        for change in &ask.changes {
            let ours: Option<(i64, Option<String>)> = tx
                .prepare_cached("SELECT at, value FROM shared WHERE key = ?1")?
                .query_row([&change.key], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            match ours {
                Some((_, value)) if value == change.value => {}
                Some((at, value)) if at >= change.at => refused.push(Shared {
                    key: change.key.clone(),
                    at,
                    value,
                }),
                _ => take(&tx, change)?,
            }
        }
        // Following one can change others, which the app should hear of now.
        if follow(&tx, now)? {
            note(&tx, now, SERVERS_FIRST)?;
        }
        let news = page(
            &tx,
            "SELECT key, at, value, rev FROM shared WHERE rev > ?1 ORDER BY rev",
            since,
        )?;
        let told: HashSet<&str> = news.entries.iter().map(|e| e.key.as_str()).collect();
        refused.retain(|e| !told.contains(e.key.as_str()));
        let mut changes = refused;
        changes.extend(news.entries);
        // What it just said itself needs no repeating.
        let said: HashMap<&str, Option<&str>> = ask
            .changes
            .iter()
            .map(|e| (e.key.as_str(), e.value.as_deref()))
            .collect();
        changes.retain(|e| said.get(e.key.as_str()) != Some(&e.value.as_deref()));
        let answer = Answer {
            copy,
            upto: news.upto.unwrap_or(since),
            more: news.more,
            changes,
        };
        // Nobody to send them to: the app asks.
        tx.execute("UPDATE shared SET unsent = 0 WHERE unsent != 0", [])?;
        tx.commit()?;
        Ok(answer)
    }

    /// The desktop app's part: follows the server's answer to `ask`, but for
    /// what the user changed here meanwhile, which is told next. Returns
    /// whether anything changed here.
    pub fn take_shared(&mut self, ask: &Ask, answer: &Answer, now: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        note(&tx, now, APPS_FIRST)?;
        let known = known(&tx)?;
        if known.copy.as_ref() != Some(&answer.copy) {
            // Another mailbox there than before: it's told everything.
            if known.copy.is_some() {
                tx.execute("UPDATE shared SET unsent = 1", [])?;
            }
        }
        for sent in &ask.changes {
            tx.prepare_cached("UPDATE shared SET unsent = 0 WHERE key = ?1 AND at = ?2")?
                .execute(params![sent.key, sent.at])?;
        }
        for change in &answer.changes {
            let newer_here: bool = tx
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM shared
                                    WHERE key = ?1 AND unsent != 0 AND at > ?2)",
                )?
                .query_row(params![change.key, change.at], |r| r.get(0))?;
            if !newer_here {
                take(&tx, change)?;
                tx.prepare_cached("UPDATE shared SET unsent = 0 WHERE key = ?1")?
                    .execute([&change.key])?;
            }
        }
        let followed = follow(&tx, now)?;
        set_setting(
            &tx,
            SERVER_KEY,
            &crate::json(&Known {
                copy: Some(answer.copy.clone()),
                since: answer.upto,
            }),
        )?;
        tx.commit()?;
        Ok(followed)
    }

    /// The desktop app goes on by itself. What it has stays; a server it's
    /// connected to later starts over with it.
    pub fn stop_sharing(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        forget(&tx)?;
        tx.commit()
    }
}

/// Forgets there was another copy.
pub(crate) fn forget(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM shared", [])?;
    conn.execute("DELETE FROM shared_templates", [])?;
    conn.execute(
        "DELETE FROM settings WHERE key IN (?1, ?2)",
        [COPY_KEY, SERVER_KEY],
    )?;
    Ok(())
}

/// Every entry this copy has now, by key.
fn here(conn: &Connection) -> Result<HashMap<String, Here>> {
    conn.prepare_cached(HERE)?
        .query_map([], |r| {
            let (value, made) = (r.get(1)?, r.get(2)?);
            Ok((r.get(0)?, Here { value, made }))
        })?
        .collect()
}

struct Here {
    value: String,
    /// When it was made, or 0.
    made: i64,
}

fn setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.prepare_cached("SELECT value FROM settings WHERE key = ?1")?
        .query_row([key], |r| r.get(0))
        .optional()
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        [key, value],
    )?;
    Ok(())
}

fn known(conn: &Connection) -> Result<Known> {
    let known = setting(conn, SERVER_KEY)?;
    Ok(known
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

fn last_rev(conn: &Connection) -> Result<i64> {
    conn.prepare_cached("SELECT COALESCE(MAX(rev), 0) FROM shared")?
        .query_row([], |r| r.get(0))
}

struct Page {
    entries: Vec<Shared>,
    /// The `rev` of the last one.
    upto: Option<i64>,
    more: bool,
}

/// As many of the entries `sql` selects (key, at, value, rev) as go in one
/// message.
fn page(conn: &Connection, sql: &str, since: i64) -> Result<Page> {
    let mut stmt = conn.prepare_cached(sql)?;
    let mut rows = match stmt.parameter_count() {
        0 => stmt.query([])?,
        _ => stmt.query([since])?,
    };
    let mut page = Page {
        entries: Vec::new(),
        upto: None,
        more: false,
    };
    let mut bytes = 0;
    while let Some(r) = rows.next()? {
        if page.entries.len() >= PAGE || bytes >= PAGE_BYTES {
            page.more = true;
            break;
        }
        let entry = Shared {
            key: r.get(0)?,
            at: r.get(1)?,
            value: r.get(2)?,
        };
        bytes += entry.key.len() + entry.value.as_ref().map_or(0, String::len);
        page.upto = Some(r.get(3)?);
        page.entries.push(entry);
    }
    Ok(page)
}

/// An entry's kind, and what's left of its key.
fn parts(key: &str) -> (&str, &str) {
    key.split_once('\n').unwrap_or((key, ""))
}

/// The email a key's rest, or an account and an email's name, stands for:
/// all stored copies of it, as Graph has one in Sent of mail to oneself.
fn emails(conn: &Connection, rest: &str) -> Result<Vec<(i64, MessageState)>> {
    let Some((email, name)) = rest.split_once('\n') else {
        return Ok(Vec::new());
    };
    let (column, names) = match name.strip_prefix('#') {
        Some(remote_id) => ("remote_id", [remote_id.to_owned(), remote_id.to_owned()]),
        None => ("message_id", [name.to_owned(), format!("<{name}>")]),
    };
    conn.prepare_cached(&format!(
        "SELECT m.id, m.state FROM messages m
         WHERE m.account_id = (SELECT id FROM accounts WHERE email = ?1)
           AND m.{column} IN (?2, ?3) ORDER BY m.date DESC, m.id DESC"
    ))?
    .query_map(params![email, names[0], names[1]], |r| {
        Ok((r.get(0)?, parse_state(&r.get::<_, String>(1)?)))
    })?
    .collect()
}

/// The account a key's rest begins with, if it's here.
fn account_of(conn: &Connection, rest: &str) -> Result<Option<i64>> {
    let email = rest.split('\n').next().unwrap_or_default();
    conn.prepare_cached("SELECT id FROM accounts WHERE email = ?1")?
        .query_row([email], |r| r.get(0))
        .optional()
}

/// Whether an email is still in the mail server's inbox, wherever the user
/// put it here.
fn in_inbox(state: MessageState) -> bool {
    matches!(
        state,
        MessageState::Inbox | MessageState::Snoozed | MessageState::Aside
    )
}

/// Names the templates that have none. One that was there before the copies
/// met is named by what's in it, so the same one gets the same name in both.
fn name_templates(conn: &Connection, now: i64, met: bool) -> Result<()> {
    conn.execute(
        "DELETE FROM shared_templates WHERE id NOT IN (SELECT id FROM templates)",
        [],
    )?;
    let new: Vec<(i64, String)> = conn
        .prepare_cached(
            "SELECT id, name || char(10) || subject || char(10) || html FROM templates
             WHERE id NOT IN (SELECT id FROM shared_templates) ORDER BY id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    for (id, content) in new {
        let mut name = format!("{:016x}", fnv(&content));
        if met {
            name = format!("{name}-{now}");
        }
        // Another just like it has the plain one.
        while conn
            .prepare_cached("INSERT OR IGNORE INTO shared_templates (id, name) VALUES (?1, ?2)")?
            .execute(params![id, name])?
            == 0
        {
            name.push('+');
        }
    }
    Ok(())
}

/// FNV-1a, which is the same on every computer and in every version.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Writes down what differs here from the last time. Entries that were there
/// before the copies met count as made at `first`.
fn note(conn: &Connection, now: i64, first: i64) -> Result<()> {
    let met: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM shared)")?
        .query_row([], |r| r.get(0))?;
    name_templates(conn, now, met)?;
    let mut here = here(conn)?;
    let known: Vec<(String, String)> = conn
        .prepare_cached("SELECT key, here FROM shared WHERE here IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    let mut gone = Vec::new();
    for (key, was) in known {
        match here.get(&key) {
            Some(now) if now.value == was => {
                here.remove(&key);
            }
            Some(_) => {}
            None => gone.push(key),
        }
    }
    let mut changed: Vec<(String, Here)> = here.into_iter().collect();
    changed.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, Here { value, made }) in changed {
        // Someone accepted without asking is no decision of the user's, who
        // may have made one elsewhere.
        let unasked = made == 0 && parts(&key).0 == "sender";
        let at = match made {
            0 if !met || unasked => first,
            0 => now,
            made => made,
        };
        changed_here(conn, &key, Some(&value), Some(&value), at, now)?;
    }
    for key in gone {
        let (kind, rest) = parts(&key);
        let about_mail = matches!(kind, "where" | "priority" | "muted" | "rsvp");
        let stored = match about_mail {
            true => emails(conn, rest)?,
            false => Vec::new(),
        };
        let removed = match kind {
            "reminder" => account_of(conn, rest)?.is_none(),
            _ => about_mail && stored.is_empty(),
        };
        if removed {
            // The email is what's gone, or its account. Should it come back,
            // so does this.
            conn.execute(
                "UPDATE shared SET here = NULL, waits = 1 WHERE key = ?1",
                [&key],
            )?;
        } else if kind == "where" && !stored.iter().any(|&(_, state)| in_inbox(state)) {
            changed_here(conn, &key, Some(MOVED), None, now, now)?;
        } else {
            changed_here(conn, &key, None, None, now, now)?;
        }
    }
    Ok(())
}

/// Writes down that the user changed an entry here, at `at` or, if that was
/// before its last change, right after it.
fn changed_here(
    conn: &Connection,
    key: &str,
    value: Option<&str>,
    here: Option<&str>,
    at: i64,
    now: i64,
) -> Result<()> {
    let known: Option<(i64, Option<String>)> = conn
        .prepare_cached("SELECT at, value FROM shared WHERE key = ?1")?
        .query_row([key], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let at = match &known {
        // Already so in the other copy: both did the same.
        Some((_, known)) if known.as_deref() == value => {
            conn.prepare_cached("UPDATE shared SET here = ?2, waits = 0 WHERE key = ?1")?
                .execute(params![key, here])?;
            return Ok(());
        }
        // The user knew what it was here, so this comes after.
        Some((last, _)) => at.max(now).max(last + 1),
        None => at,
    };
    conn.prepare_cached(
        "INSERT INTO shared (key, value, at, here, unsent, rev)
         VALUES (?1, ?2, ?3, ?4, 1, (SELECT COALESCE(MAX(rev), 0) + 1 FROM shared))
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, at = excluded.at,
             here = excluded.here, waits = 0, unsent = 1, rev = excluded.rev",
    )?
    .execute(params![key, value, at, here])?;
    Ok(())
}

/// Email `id` comes back to the Inbox by itself, for something that happened
/// at `at`. That can be long ago, if this computer was off: what the user did
/// with the email on another one since then holds.
pub(crate) fn came_back(conn: &Connection, id: i64, at: i64) -> Result<()> {
    conn.prepare_cached(concat!(
        "UPDATE shared SET value = NULL, here = NULL, at = MAX(at + 1, ?2), waits = 0,
             unsent = 1, rev = (SELECT MAX(rev) + 1 FROM shared)
         WHERE here IS NOT NULL AND key = (
             SELECT 'where' || char(10) || ",
        email_name!(),
        " FROM messages m JOIN accounts a ON a.id = m.account_id WHERE m.id = ?1)"
    ))?
    .execute(params![id, at])?;
    Ok(())
}

/// Message `id` was just stored: what was said about it before in the other
/// copy holds from the start, so it doesn't show in the Inbox, or notify,
/// for a moment. The rest waits for `note_shared`.
pub(crate) fn arrived(conn: &Connection, id: i64) -> Result<()> {
    let waiting: bool = conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM shared WHERE waits != 0)")?
        .query_row([], |r| r.get(0))?;
    if !waiting {
        return Ok(());
    }
    let name: Option<String> = conn
        .prepare_cached(concat!(
            "SELECT ",
            email_name!(),
            " FROM messages m JOIN accounts a ON a.id = m.account_id
             WHERE m.id = ?1 AND ",
            named!()
        ))?
        .query_row([id], |r| r.get(0))
        .optional()?;
    let Some(name) = name else {
        return Ok(());
    };
    for kind in ["muted", "priority", "where"] {
        let key = format!("{kind}\n{name}");
        let waiting: Option<Option<String>> = conn
            .prepare_cached("SELECT value FROM shared WHERE key = ?1 AND waits != 0")?
            .query_row([&key], |r| r.get(0))
            .optional()?;
        if let Some(Some(value)) = waiting {
            follow_one(conn, &key, Some(&value), now_ms())?;
        }
    }
    Ok(())
}

/// Takes the other copy's change of an entry. It's followed next.
fn take(conn: &Connection, change: &Shared) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO shared (key, value, at, waits, rev)
         VALUES (?1, ?2, ?3, 1, (SELECT COALESCE(MAX(rev), 0) + 1 FROM shared))
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, at = excluded.at,
             waits = CASE WHEN value IS excluded.value THEN waits ELSE 1 END, rev = excluded.rev",
    )?
    .execute(params![change.key, change.value, change.at])?;
    Ok(())
}

/// Follows the entries that wait, as far as it's possible now. What this
/// copy has of them then is no change of the user's. Returns whether it
/// followed any.
fn follow(conn: &Connection, now: i64) -> Result<bool> {
    let mut waiting: Vec<(String, Option<String>)> = conn
        .prepare_cached("SELECT key, value FROM shared WHERE waits != 0")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    if waiting.is_empty() {
        return Ok(false);
    }
    let order = |key: &str| KINDS.iter().position(|kind| *kind == parts(key).0);
    waiting.sort_by_cached_key(|(key, _)| order(key).unwrap_or(KINDS.len()));
    let mut followed = Vec::new();
    for (key, value) in waiting {
        if follow_one(conn, &key, value.as_deref(), now)? == Yes {
            followed.push((key, value));
        }
    }
    if followed.is_empty() {
        return Ok(false);
    }
    let here = here(conn)?;
    for (key, value) in followed {
        let now_here = here.get(&key).map(|h| h.value.as_str());
        conn.prepare_cached("UPDATE shared SET here = ?2, waits = 0 WHERE key = ?1")?
            .execute(params![key, now_here])?;
        // A conversation here can be two there, one muted and one not: here
        // it's the one or the other, and there it should be then.
        if parts(&key).0 == "muted" && now_here != value.as_deref() {
            changed_here(conn, &key, now_here, now_here, now, now)?;
        }
    }
    Ok(true)
}

/// Makes this copy have entry `key` as `value`. One that a newer spark-rs
/// wrote, and this one can't read, waits for its update.
fn follow_one(conn: &Connection, key: &str, value: Option<&str>, now: i64) -> Result<Followed> {
    let (kind, rest) = parts(key);
    match kind {
        "gatekeeper" => {
            match value.map(serde_json::from_str) {
                Some(Ok(mode)) => gatekeeper::set_mode(conn, mode)?,
                Some(Err(_)) => return Ok(NotYet),
                None => {
                    conn.execute("DELETE FROM settings WHERE key = 'gatekeeperMode'", [])?;
                }
            }
            Ok(Yes)
        }
        "sender" | "domain" => {
            let decision = match value.map(serde_json::from_str) {
                Some(Ok(decision)) => Some(decision),
                Some(Err(_)) => return Ok(NotYet),
                None => None,
            };
            // Some mail is from no address at all; it can't be decided on.
            let screen = match kind {
                "sender" if gatekeeper::domain_of(rest).is_none() => return Ok(Yes),
                "sender" => gatekeeper::Screen::Sender(rest.to_owned()),
                _ if rest.is_empty() || gatekeeper::is_public_domain(rest) => return Ok(Yes),
                _ => gatekeeper::Screen::Domain(rest.to_owned()),
            };
            gatekeeper::decide_in(conn, &gatekeeper::Change { screen, decision }, now)?;
            Ok(Yes)
        }
        "prioritySender" => {
            crate::priority::set_sender(conn, rest, value.is_some())?;
            Ok(Yes)
        }
        "category" => {
            let category = match value.map(serde_json::from_str::<String>) {
                Some(Ok(category)) => Some(category),
                Some(Err(_)) => return Ok(NotYet),
                None => None,
            };
            crate::set_sender_category_in(conn, rest, category.as_deref())?;
            Ok(Yes)
        }
        "neverSuggest" => {
            conn.execute(
                match value {
                    Some(_) => "INSERT OR IGNORE INTO contact_exceptions (address) VALUES (?1)",
                    None => "DELETE FROM contact_exceptions WHERE address = ?1",
                },
                [rest],
            )?;
            Ok(Yes)
        }
        "signature" => follow_signature(conn, rest, value),
        "signatureDefault" | "signatureUsed" => {
            follow_signature_of(conn, kind == "signatureDefault", rest, value)
        }
        "template" => follow_template(conn, rest, value),
        "muted" => {
            let conversations: HashSet<i64> = {
                let mut of = conn.prepare_cached(
                    "SELECT COALESCE(conversation, id) FROM messages WHERE id = ?1",
                )?;
                emails(conn, rest)?
                    .into_iter()
                    .map(|(id, _)| of.query_row([id], |r| r.get(0)))
                    .collect::<Result<_>>()?
            };
            for &conversation in &conversations {
                set_muted_in(conn, conversation, value.is_some())?;
            }
            Ok(if conversations.is_empty() && value.is_some() {
                NotYet
            } else {
                Yes
            })
        }
        "priority" => {
            let emails = emails(conn, rest)?;
            if emails.is_empty() {
                return Ok(if value.is_some() { NotYet } else { Yes });
            }
            for (id, _) in emails {
                // As its sender's mail is, unless it's said otherwise.
                conn.prepare_cached(
                    "UPDATE messages SET priority = COALESCE(?2, EXISTS (
                         SELECT 1 FROM priority_senders p WHERE p.address = messages.from_address))
                     WHERE id = ?1",
                )?
                .execute(params![id, value.map(|v| v == "true")])?;
            }
            Ok(Yes)
        }
        "where" => follow_where(conn, rest, value, now),
        "rsvp" => {
            let answer = match value.map(serde_json::from_str::<String>) {
                Some(Ok(answer)) => Some(answer),
                Some(Err(_)) => return Ok(NotYet),
                None => None,
            };
            let emails = emails(conn, rest)?;
            if emails.is_empty() && answer.is_some() {
                return Ok(NotYet);
            }
            for (id, _) in emails {
                conn.execute(
                    "UPDATE messages SET rsvp = ?2 WHERE id = ?1",
                    params![id, answer],
                )?;
            }
            Ok(Yes)
        }
        "reminder" => follow_reminder(conn, rest, value),
        _ => Ok(NotYet),
    }
}

fn follow_where(conn: &Connection, rest: &str, value: Option<&str>, now: i64) -> Result<Followed> {
    let place = match value.map(serde_json::from_str::<Where>) {
        Some(Ok(place)) => Some(place),
        Some(Err(_)) => return Ok(NotYet),
        None => None,
    };
    let mut emails = emails(conn, rest)?;
    let stored = !emails.is_empty();
    emails.retain(|&(_, state)| in_inbox(state));
    let parked = |state| state != MessageState::Inbox;
    let patch = match place {
        // The mail server says where it went, which takes it out of here too.
        Some(Where::Moved) => {
            return Ok(match emails.iter().any(|&(_, state)| parked(state)) {
                true => NotYet,
                false => Yes,
            });
        }
        None => Patch {
            state: Some(MessageState::Inbox),
            ..Default::default()
        },
        Some(Where::Snoozed(until)) => Patch {
            state: Some(MessageState::Snoozed),
            snoozed_until: until,
            ..Default::default()
        },
        Some(Where::Aside(at)) => Patch {
            state: Some(MessageState::Aside),
            aside_at: at,
            ..Default::default()
        },
    };
    let over = matches!(place, Some(Where::Snoozed(Some(until))) if until <= now);
    if place.is_none() && !emails.is_empty() && waking(conn, &emails, now)? {
        return Ok(NotYet);
    }
    if emails.is_empty() {
        // Not here, or not back in the mail server's inbox as far as this
        // copy knows. A snooze that's over isn't worth waiting for.
        return Ok(match place.is_none() || (over && stored) {
            true => Yes,
            false => NotYet,
        });
    }
    for (id, state) in emails {
        let leave = match place {
            None => !parked(state),
            _ => over && !parked(state),
        };
        if !leave {
            Store::update_in(conn, id, &patch, now)?;
        }
        if let Some(Where::Aside(at)) = place {
            // Aside already, but since another time.
            conn.prepare_cached("UPDATE messages SET aside_at = ?2 WHERE id = ?1")?
                .execute(params![id, at])?;
        }
    }
    Ok(Yes)
}

/// Whether one of these snoozed emails is about to come back here by itself:
/// it's over there already, with the other's clock ahead or its check
/// sooner. Here it should come back as it does, on top and with a word.
fn waking(conn: &Connection, emails: &[(i64, MessageState)], now: i64) -> Result<bool> {
    let mut soon = conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM messages
                        WHERE id = ?1 AND state = 'snoozed' AND snoozed_until <= ?2)",
    )?;
    for (id, _) in emails {
        if soon.query_row(params![id, now + 60_000], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn follow_reminder(conn: &Connection, rest: &str, value: Option<&str>) -> Result<Followed> {
    let mut parts = rest.splitn(2, '\n');
    let account = parts.next().unwrap_or_default();
    // The name may hold anything, the time doesn't.
    let Some((message_id, sent_at)) = parts.next().and_then(|rest| rest.rsplit_once('\n')) else {
        return Ok(NotYet);
    };
    let Ok(sent_at) = sent_at.parse::<i64>() else {
        return Ok(NotYet);
    };
    let Some(account_id) = account_of(conn, rest)? else {
        return Ok(if value.is_some() { NotYet } else { Yes });
    };
    const SAME: &str = "account_id = ?1 AND COALESCE(message_id, '') = ?2 AND sent_at = ?3";
    let Some(value) = value else {
        conn.execute(
            &format!("DELETE FROM reminders WHERE {SAME}"),
            params![account_id, message_id, sent_at],
        )?;
        return Ok(Yes);
    };
    let Ok(reminder) = serde_json::from_str::<SharedReminder>(value) else {
        return Ok(NotYet);
    };
    // One that's over and undone was in the Inbox, where it goes back
    // without a word. One moved is to come again.
    let known = conn.execute(
        &format!(
            "UPDATE reminders SET subject = ?4, to_list = ?5, if_no_reply = ?7, on_received = ?8,
                 state = CASE WHEN ?9 THEN 'done'
                              WHEN remind_at != ?6 THEN 'pending'
                              WHEN state = 'done' THEN 'due' ELSE state END,
                 due_at = CASE WHEN NOT ?9 AND state = 'done' AND remind_at = ?6
                               THEN ?6 ELSE due_at END,
                 remind_at = ?6
             WHERE {SAME}"
        ),
        params![
            account_id,
            message_id,
            sent_at,
            reminder.subject,
            reminder.to,
            reminder.at,
            reminder.if_no_reply,
            reminder.on_received,
            reminder.done,
        ],
    )?;
    if known == 0 {
        let reply_to = match &reminder.reply_to {
            Some(name) => emails(conn, &format!("{account}\n{name}"))?
                .first()
                .copied(),
            None => None,
        };
        conn.execute(
            "INSERT INTO reminders (account_id, message_id, sent_at, subject, to_list, remind_at,
                 if_no_reply, on_received, state, reply_to)
             VALUES (?1, NULLIF(?2, ''), ?3, ?4, ?5, ?6, ?7, ?8,
                     CASE WHEN ?9 THEN 'done' ELSE 'pending' END, ?10)",
            params![
                account_id,
                message_id,
                sent_at,
                reminder.subject,
                reminder.to,
                reminder.at,
                reminder.if_no_reply,
                reminder.on_received,
                reminder.done,
                reply_to.map(|(id, _)| id),
            ],
        )?;
    }
    Ok(Yes)
}

fn follow_template(conn: &Connection, name: &str, value: Option<&str>) -> Result<Followed> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM shared_templates WHERE name = ?1",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    let Some(value) = value else {
        conn.execute("DELETE FROM templates WHERE id = ?1", [id])?;
        conn.execute("DELETE FROM shared_templates WHERE name = ?1", [name])?;
        return Ok(Yes);
    };
    let Ok(t) = serde_json::from_str::<SharedTemplate>(value) else {
        return Ok(NotYet);
    };
    match id {
        Some(id) => {
            conn.execute(
                "UPDATE templates SET name = ?2, subject = ?3, html = ?4, text = ?5, position = ?6
                 WHERE id = ?1",
                params![id, t.name, t.subject, t.html, t.text, t.position],
            )?;
        }
        None => {
            conn.execute(
                "INSERT INTO templates (name, subject, html, text, position)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![t.name, t.subject, t.html, t.text, t.position],
            )?;
            conn.execute(
                "INSERT OR REPLACE INTO shared_templates (id, name) VALUES (?1, ?2)",
                params![conn.last_insert_rowid(), name],
            )?;
        }
    }
    Ok(Yes)
}

fn follow_signature(conn: &Connection, made: &str, value: Option<&str>) -> Result<Followed> {
    let Ok(made) = made.parse::<i64>() else {
        return Ok(NotYet);
    };
    let Some(value) = value else {
        conn.execute("DELETE FROM signatures WHERE created_at = ?1", [made])?;
        return Ok(Yes);
    };
    let Ok(s) = serde_json::from_str::<SharedSignature>(value) else {
        return Ok(NotYet);
    };
    let known = conn.execute(
        "UPDATE signatures SET html = ?2, text = ?3 WHERE created_at = ?1",
        params![made, s.html, s.text],
    )?;
    if known == 0 {
        conn.execute(
            "INSERT INTO signatures (created_at, html, text) VALUES (?1, ?2, ?3)",
            params![made, s.html, s.text],
        )?;
    }
    Ok(Yes)
}

/// Which signature `mailbox` starts with (`default`), or sent last.
fn follow_signature_of(
    conn: &Connection,
    default: bool,
    mailbox: &str,
    value: Option<&str>,
) -> Result<Followed> {
    let table = match default {
        true => "signature_defaults",
        false => "signature_usage",
    };
    let Some(value) = value else {
        conn.execute(
            &format!("DELETE FROM {table} WHERE mailbox = ?1"),
            [mailbox],
        )?;
        return Ok(Yes);
    };
    let Ok(of) = serde_json::from_str::<SignatureOf>(value) else {
        return Ok(NotYet);
    };
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM signatures WHERE created_at = ?1",
            [of.signature],
            |r| r.get(0),
        )
        .optional()?;
    if id.is_none() && (of.signature.is_some() || !default) {
        return Ok(NotYet);
    }
    if default {
        conn.execute(
            "INSERT OR REPLACE INTO signature_defaults (mailbox, signature_id) VALUES (?1, ?2)",
            params![mailbox, id],
        )?;
    } else {
        conn.execute(
            "INSERT OR REPLACE INTO signature_usage (mailbox, signature_id, used_at)
             VALUES (?1, ?2, ?3)",
            params![mailbox, id, of.at],
        )?;
    }
    Ok(Yes)
}

/// Forgets what no copy needs to hear of any more.
pub(crate) fn prune(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM shared
         WHERE here IS NULL AND unsent = 0 AND at > ?1 AND at < ?2
           AND (value IS NULL OR value = ?3 OR waits != 0)
           AND rev < (SELECT MAX(rev) FROM shared)",
        params![APPS_FIRST, now - KEEP_MS, MOVED],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
