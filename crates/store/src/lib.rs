//! Local storage for spark-rs: one SQLite database per profile.
//!
//! A message row keeps two views of its state. The local one (`state`,
//! `unread`, `pinned`, plus Spark-only fields like priority and snooze) is
//! what the user sees and changes. The remote one (`remote_place`,
//! `remote_unread`, `remote_pinned`) is what the server last reported.
//! `changed_at` is non-zero while they differ because of a local change, so
//! the sync engine knows what to push, and a server change only overwrites
//! local state that has nothing waiting to be pushed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

mod automation;
mod calendar;
mod changes;
mod contacts;
mod conversations;
mod drafts;
mod gatekeeper;
mod labels;
mod lists;
mod priority;
mod reminders;
mod rules;
mod search;
mod sent_copies;
mod shared;
mod signatures;
mod templates;

pub use automation::{
    AutoDraft, AutoLabel, AutomationSettings, Candidate, DRAFT_GRACE_MS, DraftInstruction,
    DraftOption, LABEL_BACKFILL_MS, LabelPush, Verdict,
};
pub use calendar::{Calendar, RemoteCalendar, RemoteEvent, StoredEvent};
pub use changes::{Changes, Mark};
pub use contacts::Contact;
pub use conversations::same_topic;
pub use drafts::{
    DraftCopy, DraftFile, DraftRemoval, DraftReservation, DraftSave, DraftSend, DraftUpload,
    QueuedDraft, SavedFile,
};
pub use gatekeeper::{
    Change, Decision, GatekeeperMode, Screen, SenderStatus, domain_of, is_public_domain,
};
pub use labels::{AiLabel, Label, LabelDraft, LabelNews, Relabeled, SavedLabel};
pub use lists::MailList;
pub use priority::PriorityUndo;
pub use reminders::{NewReminder, Reminder, ReminderChange, RemovedReminder, Woken, is_forward};
pub use rules::{
    Rule, RuleAction, RuleCondition, RuleDraft, RuleField, RuleMatch, RuleOp, RulePreview, RuleRun,
    Sorted,
};
pub use rusqlite::Error;
pub use search::{Query, Term};
pub use sent_copies::SentCopy;
pub use shared::{Answer, Ask, Shared};
pub use signatures::{DefaultSignature, Signature};
pub use templates::{NewTemplate, Template};
pub type Result<T> = rusqlite::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    Gmail,
    Microsoft,
    Imap,
}

impl AccountKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Gmail => "gmail",
            Self::Microsoft => "microsoft",
            Self::Imap => "imap",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "gmail" => Self::Gmail,
            "microsoft" => Self::Microsoft,
            _ => Self::Imap,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    #[default]
    People,
    Notifications,
    Newsletters,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageState {
    #[default]
    Inbox,
    /// Spark's Done: archived on the server.
    Done,
    Snoozed,
    /// Set Aside: parked out of the inbox without a date.
    Aside,
    Deleted,
    /// From a blocked sender, in the account's Blocked folder.
    Blocked,
    /// In another server folder (Sent, Drafts, Spam, or one of the user's
    /// folders or labels); shown through that folder.
    Filed,
}

impl MessageState {
    /// Where the server should keep a message in this state.
    pub fn place(self) -> Place {
        match self {
            Self::Done => Place::Archive,
            Self::Deleted => Place::Trash,
            Self::Filed => Place::Folder,
            Self::Blocked => Place::Blocked,
            Self::Inbox | Self::Snoozed | Self::Aside => Place::Inbox,
        }
    }
}

/// The server folder a message lives in, as far as Spark cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Inbox,
    Archive,
    Trash,
    /// The account's Blocked folder, made when first needed.
    Blocked,
    /// Wherever the message's folder is; nothing to move.
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub kind: AccountKind,
    pub email: String,
    /// The user's own name, for From.
    pub name: String,
    /// Short label for the sidebar, e.g. "Work".
    pub label: String,
    pub color: String,
    /// Backend settings (hosts, client ids), JSON owned by the mail crate.
    pub config: String,
    /// Backend sync position (UIDs, delta links), JSON owned by the mail crate.
    pub sync_state: String,
}

pub struct NewAccount<'a> {
    pub kind: AccountKind,
    pub email: &'a str,
    pub name: &'a str,
    pub label: &'a str,
    pub config: &'a str,
}

/// Colors handed to new accounts in turn.
const ACCOUNT_COLORS: [&str; 6] = [
    "#0ea5e9", "#f59e0b", "#8b5cf6", "#10b981", "#f43f5e", "#6366f1",
];

/// A message as a backend fetched it.
#[derive(Clone, Debug, Default)]
pub struct Incoming {
    pub account_id: i64,
    /// Graph's immutable id.
    pub remote_id: Option<String>,
    /// IMAP mailbox and UID.
    pub mailbox: Option<String>,
    pub uid: Option<u32>,
    pub message_id: Option<String>,
    pub thread_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub from_name: String,
    pub from_address: String,
    /// Reply-To recipients; None when a partial sync did not fetch headers.
    pub reply_to: Option<Vec<String>>,
    /// Display strings, e.g. `Ana Ruiz <ana@example.com>`.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    /// Only drafts and your own sent mail carry one.
    pub bcc: Vec<String>,
    pub subject: String,
    pub snippet: String,
    /// When it arrived, in Unix milliseconds.
    pub date: i64,
    pub text: String,
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
    pub category: Category,
    pub unread: bool,
    pub flagged: bool,
    /// The calendar invite it carries, JSON owned by the mail crate.
    pub invite: Option<String>,
    /// Whether its `List-Unsubscribe` header gives a way to leave the list;
    /// `None` when the fetch didn't read that header.
    pub unsubscribe: Option<bool>,
    /// The one-time code it carries for signing in, as the user would type
    /// it (`spark_mail::sign_in_code`).
    pub sign_in_code: Option<String>,
    /// The labels the server has on it, by name (Outlook's categories);
    /// `None` when the fetch didn't ask. Those that are the user's own go on
    /// and off as it says (`labels::observe`).
    pub labels: Option<Vec<String>>,
    /// It says it's an automatic reply, such as a vacation notice.
    pub auto_reply: bool,
    /// How much of the message the fetch brought: only a whole one fills in
    /// the body of one stored without it.
    pub body: Body,
}

/// How much of a message a fetch brought (`Incoming::body`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Body {
    /// Not said: its flags, or the headers stored mail is checked against.
    /// Stored as it comes; a body still to come stays to come.
    #[default]
    Partial,
    /// Fetched without its body, as the background download fetches older
    /// mail: `text` is only its preview, it has no HTML, and its attachments
    /// and invite are what its listing told of them. The rest comes when
    /// it's opened (`Store::fill_in_body`).
    Missing,
    /// The whole message, with its attachments and invite as far as they
    /// could be read.
    Whole,
}

/// A file attached to a stored message. Only what describes it is kept; the
/// content is fetched from the server when the user opens or forwards it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    /// e.g. "application/pdf"; empty when unknown.
    #[serde(default)]
    pub mime: String,
    /// Decoded size in bytes; 0 when unknown.
    #[serde(default)]
    pub size: u64,
    /// Graph's attachment id. IMAP attachments are found by position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
}

/// A file queued with an outgoing message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxFile {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

/// A send in the queue (`Store::outbox_sends`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedSend {
    /// Its outbox id.
    pub id: i64,
    pub account_id: i64,
    /// The draft, as JSON.
    pub draft: String,
    pub send_at: i64,
    /// A try of it is under way (`Store::claim_send`).
    pub sending: bool,
}

/// Where the server keeps a stored message, for fetching it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub account_id: i64,
    pub remote_id: Option<String>,
    pub mailbox: Option<String>,
    pub uid: Option<u32>,
    pub message_id: Option<String>,
    pub remote_place: Place,
    /// Its sender, subject and date as stored: to tell it from another
    /// email with its Message-ID, as a changed copy sent again has.
    pub from_address: String,
    pub subject: String,
    pub date: i64,
}

/// What `add_incoming` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    New(i64),
    /// Already stored; its server location and flags were refreshed.
    Known(i64),
}

/// A list row: everything but the bodies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: i64,
    pub account_id: i64,
    pub category: Category,
    pub state: MessageState,
    pub snoozed_until: Option<i64>,
    pub unread: bool,
    pub pinned: bool,
    pub priority: bool,
    pub screening: bool,
    pub from_name: String,
    pub from_address: String,
    /// Reply-To display entries; an empty list means replies use From.
    pub reply_to: Vec<String>,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub attachment: Option<String>,
    /// The stored folders that hold it, by id.
    pub folders: Vec<i64>,
    /// While Filed, the folder it's kept in (its home), if known.
    pub folder: Option<i64>,
    /// Who it's to, as display strings; Sent and Drafts list them.
    pub to: Vec<String>,
    /// The conversation it's part of (see `conversations`): messages that
    /// share it show together in the thread view.
    pub conversation: i64,
    /// When it last came back from Snooze or Set Aside (Unix ms): the Inbox
    /// puts it there, at the top, rather than at its date.
    pub returned_at: Option<i64>,
    /// While it's set aside, since when (Unix ms); `None` for mail set aside
    /// before that was kept.
    pub aside_at: Option<i64>,
    /// Its conversation is muted: new mail in it doesn't notify.
    pub muted: bool,
    /// A reminder that came due on it: it waits in the Inbox until Done.
    pub reminder: Option<DueReminder>,
    /// The calendar invite it carries, by kind ("invitation", "reply",
    /// "cancellation", "proposal"), for the Invitations and Responses cards.
    pub invite_kind: Option<String>,
    /// The Auto-Label it shows (see `automation`).
    pub auto_label: Option<AutoLabel>,
    /// The user's own labels on it, by id (see `labels`).
    pub labels: Vec<i64>,
    /// The newest draft inbox automation wrote in reply to it, by id.
    pub auto_draft: Option<i64>,
    /// How many times its content was filled in after it was stored: its
    /// body (`Store::fill_in_body`), or attachments and an invite the
    /// server couldn't give then (`Store::fill_in_remote`). A body read
    /// before, or what a search found in it, is out of date when it moves.
    pub content_rev: i64,
    /// Whether it can be unsubscribed from (`Incoming::unsubscribe`);
    /// `None` for mail whose headers weren't read for it.
    pub unsubscribe: Option<bool>,
    /// The one-time code it carries for signing in (`Incoming::sign_in_code`).
    pub sign_in_code: Option<String>,
}

/// A reminder in the Inbox, on the email it came back as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DueReminder {
    pub id: i64,
    /// When it came due (Unix ms).
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub reply_to: Vec<String>,
    pub text: String,
    pub html: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub attachments: Vec<Attachment>,
    /// The calendar invite it carries (JSON owned by the mail crate), and
    /// the answer to it sent from here.
    pub invite: Option<String>,
    pub rsvp: Option<String>,
    /// Stored without its body (`Body::Missing`): `text` is its preview
    /// until the body is downloaded.
    pub body_missing: bool,
}

/// Threading headers of a stored message, for replies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Headers {
    pub message_id: Option<String>,
    pub references: Option<String>,
    pub remote_id: Option<String>,
}

/// Fields the user may change; absent fields stay as they are.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Patch {
    pub state: Option<MessageState>,
    pub snoozed_until: Option<i64>,
    pub unread: Option<bool>,
    pub pinned: Option<bool>,
    pub priority: Option<bool>,
    /// Files it into this folder of its own account: Filed there, or Done
    /// or Deleted for the Archive or Trash folder. Takes precedence over
    /// `state`.
    pub folder: Option<i64>,
    /// Puts it in the Inbox at this time rather than at its date
    /// (`Message::returned_at`).
    pub returned_at: Option<i64>,
    /// With `state` Aside, since when: undo puts it back where it was in
    /// the list (`Message::aside_at`). Else since now.
    pub aside_at: Option<i64>,
}

/// A local change the server hasn't seen yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: i64,
    pub remote_id: Option<String>,
    pub mailbox: Option<String>,
    pub uid: Option<u32>,
    pub message_id: Option<String>,
    pub place: Place,
    /// For filed mail, its home folder: the stored id, and the server's
    /// (IMAP mailbox or Graph folder id). `None` leaves it where it is.
    pub folder: Option<(i64, String)>,
    pub unread: bool,
    pub pinned: bool,
    pub remote_place: Place,
    /// The folder the server has it in, when `remote_place` is `Folder`.
    pub remote_folder: Option<i64>,
    pub remote_unread: bool,
    pub remote_pinned: bool,
}

/// Where a message ended up after a push, for IMAP: the new mailbox, and the
/// UID when known.
pub struct Pushed<'a> {
    pub mailbox: Option<&'a str>,
    pub uid: Option<u32>,
}

/// What a server folder is for. Folders without a role are the user's own
/// folders or labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderRole {
    Sent,
    Drafts,
    /// Where Done moves mail (Gmail: All Mail).
    Archive,
    Trash,
    Spam,
    /// Gmail's Starred, which is Pins here.
    Flagged,
    /// Where mail from blocked senders goes, as in Spark.
    Blocked,
}

impl FolderRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Archive => "archive",
            Self::Trash => "trash",
            Self::Spam => "spam",
            Self::Flagged => "flagged",
            Self::Blocked => "blocked",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "sent" => Self::Sent,
            "drafts" => Self::Drafts,
            "archive" => Self::Archive,
            "trash" => Self::Trash,
            "spam" => Self::Spam,
            "flagged" => Self::Flagged,
            "blocked" => Self::Blocked,
            _ => return None,
        })
    }

    /// The state and server place of mail found only in such a folder.
    fn placement(role: Option<Self>) -> (MessageState, Place) {
        match role {
            Some(Self::Archive) => (MessageState::Done, Place::Archive),
            Some(Self::Trash) => (MessageState::Deleted, Place::Trash),
            Some(Self::Blocked) => (MessageState::Blocked, Place::Blocked),
            _ => (MessageState::Filed, Place::Folder),
        }
    }
}

/// A folder as a backend listed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFolder {
    /// The IMAP mailbox name or Graph folder id.
    pub remote_id: String,
    /// The parent's `remote_id`, if the folder is nested.
    pub parent: Option<String>,
    /// Display name, without the parents.
    pub name: String,
    pub role: Option<FolderRole>,
    /// False for IMAP folders that only hold other folders.
    pub selectable: bool,
}

/// A stored server folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: i64,
    pub account_id: i64,
    pub remote_id: String,
    pub parent_id: Option<i64>,
    pub name: String,
    pub role: Option<FolderRole>,
    pub selectable: bool,
    /// Backend sync position, JSON owned by the mail crate.
    pub sync_state: String,
    /// When its messages were last synced (Unix ms); `None` until the first time.
    pub synced_at: Option<i64>,
}

pub struct Store {
    conn: Connection,
    /// Who to suggest as a recipient, kept between queries (see `contacts`).
    people: RefCell<Option<contacts::People>>,
    /// Names this opening's log of changed messages (see `changes`).
    log: i64,
    /// Reminders seen past their time and waiting for a sync, by id and
    /// time, with when that was first seen (see `wake_reminders`).
    overdue: HashMap<(i64, i64), i64>,
}

/// Sync writes that commit together, so a fetched chunk or page of mail
/// takes one transaction rather than one per message: see `Store::batch`.
pub struct Batch<'a> {
    conn: &'a Connection,
}

/// Statements kept prepared. A sync runs the same few dozen for every
/// message; rusqlite keeps 16 by default.
const STATEMENT_CACHE: usize = 64;

const SCHEMA: &str = "
CREATE TABLE accounts (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    email TEXT NOT NULL UNIQUE COLLATE NOCASE,
    name TEXT NOT NULL,
    label TEXT NOT NULL,
    color TEXT NOT NULL,
    config TEXT NOT NULL,
    sync_state TEXT NOT NULL DEFAULT '{}',
    position INTEGER NOT NULL
);

CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id TEXT,
    mailbox TEXT,
    uid INTEGER,
    message_id TEXT,
    thread_id TEXT,
    in_reply_to TEXT,
    refs TEXT,
    from_name TEXT NOT NULL,
    from_address TEXT NOT NULL COLLATE NOCASE,
    to_list TEXT NOT NULL,
    cc_list TEXT NOT NULL,
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    date INTEGER NOT NULL,
    text_body TEXT NOT NULL,
    html_body TEXT,
    attachments TEXT NOT NULL,
    category TEXT NOT NULL,
    state TEXT NOT NULL,
    snoozed_until INTEGER,
    unread INTEGER NOT NULL,
    pinned INTEGER NOT NULL,
    priority INTEGER NOT NULL DEFAULT 0,
    screening INTEGER NOT NULL DEFAULT 0,
    remote_place TEXT NOT NULL,
    remote_unread INTEGER NOT NULL,
    remote_pinned INTEGER NOT NULL,
    changed_at INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX messages_remote_id ON messages(account_id, remote_id) WHERE remote_id IS NOT NULL;
CREATE UNIQUE INDEX messages_uid ON messages(account_id, mailbox, uid) WHERE uid IS NOT NULL;
CREATE INDEX messages_message_id ON messages(account_id, message_id);
CREATE INDEX messages_sender ON messages(account_id, from_address);
CREATE INDEX messages_date ON messages(date DESC);

-- Gatekeeper decisions per sender (until version 14, see `gatekeeper`).
CREATE TABLE senders (
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    address TEXT NOT NULL COLLATE NOCASE,
    status TEXT NOT NULL,
    PRIMARY KEY (account_id, address)
);

-- Messages waiting for their send time (the undo window or Send Later).
CREATE TABLE outbox (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    draft TEXT NOT NULL,
    send_at INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued'
);
";

/// Version 2: files attached to queued messages, copied in when queued so
/// a later send doesn't depend on the originals.
const SCHEMA_2: &str = "
CREATE TABLE outbox_files (
    id INTEGER PRIMARY KEY,
    outbox_id INTEGER NOT NULL REFERENCES outbox(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    mime TEXT NOT NULL,
    data BLOB NOT NULL
);
CREATE INDEX outbox_files_outbox ON outbox_files(outbox_id, position);
";

/// Version 3: the accounts' server folders, and which stored messages each
/// folder holds (its newest ones). A message can be in several folders
/// (Gmail labels); `messages.mailbox`/`uid` stay its one location for moves.
const SCHEMA_3: &str = "
CREATE TABLE folders (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_id TEXT NOT NULL,
    parent_remote TEXT,
    name TEXT NOT NULL,
    role TEXT,
    selectable INTEGER NOT NULL DEFAULT 1,
    position INTEGER NOT NULL,
    sync_state TEXT NOT NULL DEFAULT '{}',
    synced_at INTEGER,
    UNIQUE (account_id, remote_id)
);

CREATE TABLE folder_members (
    folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    uid INTEGER,
    PRIMARY KEY (folder_id, message_id)
);
CREATE INDEX folder_members_message ON folder_members(message_id);

-- Stored by a folder sync and not yet seen in the inbox: if the inbox has
-- it later, it arrives as new mail (Gatekeeper, blocked senders, notifications).
ALTER TABLE messages ADD COLUMN folder_only INTEGER NOT NULL DEFAULT 0;
";

/// Version 4: which folder filed mail lives in, locally and on the server,
/// like `state` and `remote_place`.
const SCHEMA_4: &str = "
-- The folder a Filed message is kept in. It stays when the message is
-- marked Done or deleted, so undoing that puts it back.
ALTER TABLE messages ADD COLUMN home_folder_id INTEGER REFERENCES folders(id) ON DELETE SET NULL;
-- The folder the server has it in, while remote_place is 'folder'.
ALTER TABLE messages ADD COLUMN remote_folder_id INTEGER REFERENCES folders(id) ON DELETE SET NULL;

-- Mail filed before: in its IMAP mailbox, else the first folder that lists it.
UPDATE messages SET remote_folder_id = COALESCE(
        (SELECT f.id FROM folders f
         WHERE f.account_id = messages.account_id AND f.remote_id = messages.mailbox),
        (SELECT fm.folder_id FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
         WHERE fm.message_id = messages.id ORDER BY f.role IS NOT NULL, f.position LIMIT 1))
 WHERE remote_place = 'folder';
UPDATE messages SET home_folder_id = remote_folder_id WHERE state = 'filed';
";

/// Version 7: the calendar invite an email carries, and the answer the
/// user sent to it from here.
const SCHEMA_7: &str = "
ALTER TABLE messages ADD COLUMN invite TEXT;
ALTER TABLE messages ADD COLUMN rsvp TEXT;
";

/// Version 28: a send's outbox id is never given to another (AUTOINCREMENT),
/// so what holds on to it (a try's failures, an Edit waiting out a try)
/// can't come to mean another send, maybe another account's.
const SCHEMA_28: &str = "
CREATE TABLE outbox_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    draft TEXT NOT NULL,
    send_at INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    draft_message INTEGER REFERENCES messages(id) ON DELETE SET NULL
);
INSERT INTO outbox_new (id, account_id, draft, send_at, status, draft_message)
    SELECT id, account_id, draft, send_at, status, draft_message FROM outbox;
DROP TABLE outbox;
ALTER TABLE outbox_new RENAME TO outbox;
";

/// A message with no change waiting to be pushed, not snoozed and not set
/// aside: nothing about it is the user's alone but its priority.
const SETTLED: &str = "changed_at = 0 AND state NOT IN ('snoozed', 'aside')";

/// A message a pending local change takes out of folder `?1` (its server
/// folder): until the change is pushed, syncs of that folder don't list it.
const LEAVING: &str = "changed_at != 0 AND remote_place = 'folder' AND remote_folder_id = ?1
     AND NOT (state = 'filed' AND home_folder_id IS ?1)";

/// A message a pending local change files into folder `?1`: until the
/// change is pushed, syncs of that folder keep listing it.
const ARRIVING: &str = "changed_at != 0 AND state = 'filed' AND home_folder_id = ?1";

/// A message's local and server sides, for `Pending`; see `pending_row`.
const PENDING_SELECT: &str = "SELECT m.id, m.remote_id, m.mailbox, m.uid, m.message_id, m.state,
        m.unread, m.pinned, m.remote_place, m.remote_unread, m.remote_pinned,
        m.home_folder_id, f.remote_id, m.remote_folder_id
     FROM messages m LEFT JOIN folders f ON f.id = m.home_folder_id";

/// The rows of `PENDING_SELECT` that `Store::pending` returns: account
/// `?1`'s changes made at `?2` or before. `changed_at != 0` lets it use the
/// `messages_pending` index, which also gives the order.
const PENDING_SETTLED: &str = "WHERE m.account_id = ?1 AND m.changed_at != 0 AND m.changed_at <= ?2
     ORDER BY m.changed_at";

/// `Store::wake_snoozed` at time `?1`. Its first two conditions are the
/// `messages_due_snooze` index's, so it only looks at snoozed mail.
static WAKE_SNOOZED: LazyLock<String> = LazyLock::new(|| {
    let blocked = gatekeeper::SENDER_BLOCKED;
    format!(
        "UPDATE messages SET
            state = CASE WHEN {blocked} THEN 'blocked' ELSE 'inbox' END,
            screening = CASE WHEN {blocked} THEN 0 ELSE screening END,
            returned_at = CASE WHEN {blocked} THEN NULL ELSE ?1 END,
            snoozed_until = NULL,
            changed_at = CASE WHEN {blocked} THEN ?1 ELSE changed_at END
         WHERE state = 'snoozed' AND snoozed_until IS NOT NULL AND snoozed_until <= ?1
         RETURNING id, COALESCE(conversation, id), date"
    )
});

fn pending_row(r: &Row) -> Result<Pending> {
    let place = parse_state(&r.get::<_, String>(5)?).place();
    let home: (Option<i64>, Option<String>) = (r.get(11)?, r.get(12)?);
    Ok(Pending {
        id: r.get(0)?,
        remote_id: r.get(1)?,
        mailbox: r.get(2)?,
        uid: r.get(3)?,
        message_id: r.get(4)?,
        place,
        folder: match home {
            (Some(id), Some(remote_id)) if place == Place::Folder => Some((id, remote_id)),
            _ => None,
        },
        unread: r.get(6)?,
        pinned: r.get(7)?,
        remote_place: parse_place(&r.get::<_, String>(8)?),
        remote_folder: r.get(13)?,
        remote_unread: r.get(9)?,
        remote_pinned: r.get(10)?,
    })
}

const MESSAGE_COLUMNS: &str = "id, account_id, category, state, snoozed_until, unread, pinned, \
     priority, screening, from_name, from_address, subject, snippet, date, attachments, \
     (SELECT group_concat(folder_id) FROM folder_members WHERE message_id = messages.id), \
     CASE WHEN state = 'filed' THEN home_folder_id END, to_list, COALESCE(conversation, id), reply_to_list, \
     returned_at, EXISTS (SELECT 1 FROM muted WHERE muted.conversation = COALESCE(messages.conversation, messages.id)), \
     (SELECT id FROM reminders WHERE message_row = messages.id AND state = 'due' ORDER BY remind_at LIMIT 1), \
     (SELECT COALESCE(due_at, remind_at) FROM reminders WHERE message_row = messages.id AND state = 'due' ORDER BY remind_at LIMIT 1), \
     json_extract(invite, '$.kind'), \
     (SELECT label FROM auto_labels WHERE message_id = messages.id), \
     (SELECT draft_id FROM auto_drafts WHERE message_id = messages.id ORDER BY created_at DESC, draft_id DESC LIMIT 1), \
     content_rev, unsubscribe, sign_in_code, aside_at, \
     (SELECT group_concat(label_id) FROM (SELECT label_id FROM message_labels \
          WHERE message_id = messages.id AND taken_off = 0 ORDER BY label_id))";

/// The messages the list shows: all but drafts waiting in the outbox to be sent.
const LISTED: &str = "id NOT IN (SELECT draft_message FROM outbox WHERE draft_message IS NOT NULL)";

const FOLDER_COLUMNS: &str = "f.id, f.account_id, f.remote_id, p.id, f.name, f.role, f.selectable, \
     f.sync_state, f.synced_at";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::configure(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::configure(Connection::open_in_memory()?)
    }

    /// Copies the mailbox file `from`, which stays as it is, to `to`, which
    /// mustn't exist yet, for another computer to go on from. What waited to
    /// go out stays with the original (`forget_outgoing`). `None` if a newer
    /// spark-rs wrote it than this one can read. A damaged one is an error:
    /// its files may have been copied one by one while spark-rs changed them.
    pub fn copy(from: &Path, to: &Path) -> Result<Option<Self>> {
        let version = |conn: &Connection| -> Result<i64> {
            conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        };
        let source = Connection::open_with_flags(
            from,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        if version(&source)? > version(&Self::open_in_memory()?.conn)? {
            return Ok(None);
        }
        let check: String = source.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
        if check != "ok" {
            let damaged = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
            let detail = "that file is damaged".to_owned();
            return Err(rusqlite::Error::SqliteFailure(damaged, Some(detail)));
        }
        source.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        let copy = Self::open(to)?;
        copy.forget_outgoing()?;
        Ok(Some(copy))
    }

    /// Drops everything waiting to go to the mail servers: queued mail,
    /// changes to emails, drafts and labels. The emails stay as they are here,
    /// and who was blocked was decided elsewhere (`Store::blocked_here`).
    fn forget_outgoing(&self) -> Result<()> {
        self.conn.execute_batch(
            "BEGIN;
             DELETE FROM outbox;
             DELETE FROM sent_copies;
             DELETE FROM draft_uploads;
             DELETE FROM draft_removals;
             DELETE FROM label_pushes;
             UPDATE messages SET changed_at = 0 WHERE changed_at != 0;
             UPDATE gatekeeper_senders SET decided_at = 0;
             UPDATE gatekeeper_domains SET decided_at = 0;
             COMMIT;",
        )?;
        // Nor is it the copy a server or the desktop app shares with.
        shared::forget(&self.conn)
    }

    fn configure(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 1 {
            conn.execute_batch(SCHEMA)?;
            conn.pragma_update(None, "user_version", 1)?;
        }
        if version < 2 {
            conn.execute_batch(SCHEMA_2)?;
            conn.pragma_update(None, "user_version", 2)?;
        }
        if version < 3 {
            conn.execute_batch(SCHEMA_3)?;
            conn.pragma_update(None, "user_version", 3)?;
        }
        if version < 4 {
            conn.execute_batch(SCHEMA_4)?;
            conn.pragma_update(None, "user_version", 4)?;
        }
        if version < 5 {
            conn.execute_batch(drafts::SCHEMA_DRAFTS)?;
            conn.pragma_update(None, "user_version", 5)?;
        }
        if version < 6 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(conversations::SCHEMA_CONVERSATIONS)?;
            conversations::backfill(&tx)?;
            tx.pragma_update(None, "user_version", 6)?;
            tx.commit()?;
        }
        if version < 7 {
            conn.execute_batch(SCHEMA_7)?;
            conn.pragma_update(None, "user_version", 7)?;
        }
        if version < 8 {
            conn.execute_batch(calendar::SCHEMA_CALENDAR)?;
            conn.pragma_update(None, "user_version", 8)?;
        }
        if version < 9 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(search::SCHEMA_SEARCH)?;
            tx.pragma_update(None, "user_version", 9)?;
            tx.commit()?;
        }
        if version < 10 {
            conn.execute_batch(signatures::SCHEMA_SIGNATURES)?;
            conn.pragma_update(None, "user_version", 10)?;
        }
        if version < 11 {
            conn.execute_batch(contacts::SCHEMA_CONTACTS)?;
            conn.pragma_update(None, "user_version", 11)?;
        }
        if version < 12 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "ALTER TABLE messages ADD COLUMN reply_to_list TEXT NOT NULL DEFAULT '[]';
                 CREATE TABLE draft_options (
                    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
                    send_later TEXT NOT NULL
                 );",
            )?;
            tx.pragma_update(None, "user_version", 12)?;
            tx.commit()?;
        }
        if version < 13 {
            // Blocked mail used to stay in the server's inbox: move it out.
            conn.execute(
                "UPDATE messages SET changed_at = ?1 WHERE state = 'blocked' AND remote_place != 'blocked'",
                [now_ms()],
            )?;
            conn.pragma_update(None, "user_version", 13)?;
        }
        if version < 14 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(gatekeeper::SCHEMA_GATEKEEPER)?;
            gatekeeper::migrate(&tx, now_ms())?;
            tx.pragma_update(None, "user_version", 14)?;
            tx.commit()?;
        }
        if version < 15 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "ALTER TABLE messages ADD COLUMN returned_at INTEGER;
                 -- Muted conversations, by id (`Message::conversation`).
                 CREATE TABLE muted (conversation INTEGER PRIMARY KEY);",
            )?;
            tx.pragma_update(None, "user_version", 15)?;
            tx.commit()?;
        }
        if version < 16 {
            conn.execute_batch(priority::SCHEMA_PRIORITY)?;
            conn.pragma_update(None, "user_version", 16)?;
        }
        if version < 17 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(reminders::SCHEMA_REMINDERS)?;
            tx.pragma_update(None, "user_version", 17)?;
            tx.commit()?;
        }
        if version < 18 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(calendar::SCHEMA_CALENDAR_OWN)?;
            tx.pragma_update(None, "user_version", 18)?;
            tx.commit()?;
        }
        if version < 19 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- What each email's headers say, under a category the user chose for its sender.
                 ALTER TABLE messages ADD COLUMN auto_category TEXT;
                 UPDATE messages SET auto_category = category;
                 -- Spark's Change category, per sender (every account).
                 CREATE TABLE sender_categories (
                     address TEXT PRIMARY KEY COLLATE NOCASE,
                     category TEXT NOT NULL
                 );",
            )?;
            tx.pragma_update(None, "user_version", 19)?;
            tx.commit()?;
        }
        if version < 20 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(templates::SCHEMA_TEMPLATES)?;
            tx.pragma_update(None, "user_version", 20)?;
            tx.commit()?;
        }
        if version < 21 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- Names the email's attachments kept on this computer: a stored id
                 -- can be another email's once the first is gone, this can't.
                 ALTER TABLE messages ADD COLUMN files_key TEXT;",
            )?;
            tx.pragma_update(None, "user_version", 21)?;
            tx.commit()?;
        }
        if version < 22 {
            // The few messages the background timers check for every few
            // seconds, so an idle check doesn't scan the whole mailbox:
            // changes waiting to be pushed, and snoozed mail.
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "CREATE INDEX messages_pending ON messages(account_id, changed_at)
                    WHERE changed_at != 0;
                 CREATE INDEX messages_due_snooze ON messages(snoozed_until)
                    WHERE state = 'snoozed' AND snoozed_until IS NOT NULL;",
            )?;
            tx.pragma_update(None, "user_version", 22)?;
            tx.commit()?;
        }
        if version < 23 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(automation::SCHEMA_AUTOMATION)?;
            tx.pragma_update(None, "user_version", 23)?;
            tx.commit()?;
        }
        if version < 24 {
            let tx = conn.unchecked_transaction()?;
            automation::add_draft_queue(&tx)?;
            tx.pragma_update(None, "user_version", 24)?;
            tx.commit()?;
        }
        if version < 25 {
            let tx = conn.unchecked_transaction()?;
            automation::add_server_version(&tx)?;
            tx.pragma_update(None, "user_version", 25)?;
            tx.commit()?;
        }
        if version < 26 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- Stored without its body, which downloads when it's opened
                 -- (`Body::Missing`).
                 ALTER TABLE messages ADD COLUMN body_missing INTEGER NOT NULL DEFAULT 0;",
            )?;
            tx.pragma_update(None, "user_version", 26)?;
            tx.commit()?;
        }
        if version < 27 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- Counts what was filled in of its content after it was stored
                 -- (`Message::content_rev`).
                 ALTER TABLE messages ADD COLUMN content_rev INTEGER NOT NULL DEFAULT 0;",
            )?;
            tx.pragma_update(None, "user_version", 27)?;
            tx.commit()?;
        }
        if version < 28 {
            // SQLite's way to change a table: build it anew and copy it
            // over, with foreign keys off so dropping the old one leaves
            // the queued files that refer to it be.
            conn.pragma_update(None, "foreign_keys", false)?;
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA_28)?;
            tx.pragma_update(None, "user_version", 28)?;
            tx.commit()?;
            conn.pragma_update(None, "foreign_keys", true)?;
        }
        if version < 29 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- Whether its List-Unsubscribe header gives a way to leave the
                 -- list (`Message::unsubscribe`); NULL for mail stored before.
                 ALTER TABLE messages ADD COLUMN unsubscribe INTEGER;",
            )?;
            tx.pragma_update(None, "user_version", 29)?;
            tx.commit()?;
        }
        if version < 30 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "-- The one-time code it carries for signing in
                 -- (`Message::sign_in_code`); NULL for mail stored before.
                 ALTER TABLE messages ADD COLUMN sign_in_code TEXT;",
            )?;
            tx.pragma_update(None, "user_version", 30)?;
            tx.commit()?;
        }
        if version < 31 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(reminders::SCHEMA_ON_RECEIVED)?;
            tx.pragma_update(None, "user_version", 31)?;
            tx.commit()?;
        }
        if version < 32 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(reminders::SCHEMA_CAME_DUE)?;
            tx.execute_batch(sent_copies::SCHEMA_SENT_COPIES)?;
            tx.pragma_update(None, "user_version", 32)?;
            tx.commit()?;
        }
        if version < 33 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(labels::SCHEMA_LABELS)?;
            tx.pragma_update(None, "user_version", 33)?;
            tx.commit()?;
        }
        if version < 34 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(rules::SCHEMA_RULES)?;
            tx.pragma_update(None, "user_version", 34)?;
            tx.commit()?;
        }
        if version < 35 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(gatekeeper::SCHEMA_DECIDED_AT)?;
            tx.pragma_update(None, "user_version", 35)?;
            tx.commit()?;
        }
        if version < 36 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(shared::SCHEMA_SHARED)?;
            tx.pragma_update(None, "user_version", 36)?;
            tx.commit()?;
        }
        shared::prune(&conn, now_ms())?;
        conn.execute_batch(contacts::WATCH_CONTACTS)?;
        conn.execute_batch(&changes::WATCH_MESSAGES)?;
        conn.execute_batch(drafts::WATCH_SENDS)?;
        conn.execute_batch(labels::LABEL_NEWS)?;
        Ok(Self {
            conn,
            people: RefCell::default(),
            log: changes::new_log(),
            overdue: HashMap::new(),
        })
    }

    /// Version of the SQLite library compiled into the binary.
    pub fn sqlite_version() -> &'static str {
        rusqlite::version()
    }

    /// Whether full-text search (FTS5) is available; message search depends on it.
    pub fn has_fts5(&self) -> Result<bool> {
        self.conn.query_row(
            "SELECT sqlite_compileoption_used('ENABLE_FTS5')",
            [],
            |row| row.get(0),
        )
    }

    // ---- accounts ----

    pub fn add_account(&self, new: &NewAccount) -> Result<Account> {
        let position: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM accounts",
            [],
            |r| r.get(0),
        )?;
        let color = ACCOUNT_COLORS[position as usize % ACCOUNT_COLORS.len()];
        self.conn.execute(
            "INSERT INTO accounts (kind, email, name, label, color, config, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                new.kind.as_str(),
                new.email,
                new.name,
                new.label,
                color,
                new.config,
                position
            ],
        )?;
        let id = self.conn.last_insert_rowid();
        gatekeeper::welcome_colleagues(&self.conn, new.email, now_ms())?;
        rules::account_added(&self.conn, id, now_ms())?;
        Ok(self.account(id)?.expect("just inserted"))
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, email, name, label, color, config, sync_state
             FROM accounts ORDER BY position",
        )?;
        stmt.query_map([], account_row)?.collect()
    }

    pub fn account(&self, id: i64) -> Result<Option<Account>> {
        self.conn
            .query_row(
                "SELECT id, kind, email, name, label, color, config, sync_state
                 FROM accounts WHERE id = ?1",
                [id],
                account_row,
            )
            .optional()
    }

    pub fn has_accounts(&self) -> Result<bool> {
        self.conn
            .query_row("SELECT EXISTS (SELECT 1 FROM accounts)", [], |r| r.get(0))
    }

    /// Removes the account and everything stored for it.
    /// Removes an account with its mail, and takes it out of the inbox
    /// automation settings: an account added later can get its id.
    pub fn remove_account(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
        automation::forget_account(&tx, id)?;
        tx.commit()
    }

    pub fn rename_account(&self, id: i64, label: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE accounts SET label = ?2 WHERE id = ?1",
            params![id, label],
        )?;
        Ok(())
    }

    pub fn set_account_config(&self, id: i64, config: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE accounts SET config = ?2 WHERE id = ?1",
            params![id, config],
        )?;
        Ok(())
    }

    pub fn set_sync_state(&self, id: i64, sync_state: &str) -> Result<()> {
        set_sync_state_in(&self.conn, id, sync_state)
    }

    // ---- incoming mail ----

    /// Runs `write` in one transaction: everything it stored commits
    /// together when it returns `Ok`, and none of it does if it fails. Syncs
    /// store each fetched chunk or page of mail this way, and move their
    /// position past a chunk only once its batch has returned. The store is
    /// locked for everyone else meanwhile, so keep a batch to one chunk.
    pub fn batch<T>(&mut self, write: impl FnOnce(&Batch) -> Result<T>) -> Result<T> {
        let tx = self.conn.transaction()?;
        let written = write(&Batch { conn: &tx })?;
        tx.commit()?;
        Ok(written)
    }

    /// Stores a fetched message, or refreshes the stored copy. A message is
    /// recognized by its remote id, its mailbox and UID, or failing those its
    /// Message-ID (it may have left the inbox and come back with a new UID).
    ///
    /// With `screen_new_senders`, mail from a new sender waits in the
    /// Gatekeeper (see `gatekeeper::arrival`); without it (the first sync)
    /// the sender is accepted.
    pub fn add_incoming(&mut self, m: &Incoming, screen_new_senders: bool) -> Result<Added> {
        self.batch(|b| b.add_incoming(m, screen_new_senders))
    }

    pub fn has_remote_id(&self, account_id: i64, remote_id: &str) -> Result<bool> {
        has_remote_id_in(&self.conn, account_id, remote_id)
    }

    /// The Graph ids of `account_id`'s messages, with their row ids, but for
    /// those with a change waiting to be pushed, snoozed or set aside: the
    /// ones settled enough to be keyed anew (`rekey_remote`).
    pub fn settled_remote_ids(&self, account_id: i64) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, remote_id FROM messages
             WHERE account_id = ?1 AND remote_id IS NOT NULL AND {SETTLED}"
        ))?;
        stmt.query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// Keys message `id` of `account_id` by Graph id `remote_id` from now
    /// on. If another message has that id already, it's the same mail
    /// stored twice: `id` goes, its reminders and priority (which only
    /// spark-rs keeps) moving to the other, whose state is the server's.
    /// With `None`, the server has no mail by the id it has, and it goes.
    /// Does nothing unless it's still settled (`settled_remote_ids`);
    /// returns whether it did something.
    pub fn rekey_remote(
        &mut self,
        account_id: i64,
        id: i64,
        remote_id: Option<&str>,
    ) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let settled: bool = tx
            .query_row(
                &format!("SELECT {SETTLED} FROM messages WHERE id = ?1 AND account_id = ?2"),
                params![id, account_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false);
        if !settled {
            return Ok(false);
        }
        let twin: Option<i64> = match remote_id {
            Some(remote_id) => tx
                .query_row(
                    "SELECT id FROM messages WHERE account_id = ?1 AND remote_id = ?2 AND id != ?3",
                    params![account_id, remote_id, id],
                    |r| r.get(0),
                )
                .optional()?,
            None => None,
        };
        match (remote_id, twin) {
            (Some(remote_id), None) => {
                tx.execute(
                    "UPDATE messages SET remote_id = ?2 WHERE id = ?1",
                    params![id, remote_id],
                )?;
            }
            (_, Some(twin)) => {
                tx.execute(
                    "UPDATE messages SET priority = MAX(priority, (SELECT priority FROM messages WHERE id = ?2))
                     WHERE id = ?1",
                    params![twin, id],
                )?;
                tx.execute(
                    "UPDATE reminders SET reply_to = ?1 WHERE reply_to = ?2",
                    params![twin, id],
                )?;
                tx.execute(
                    "UPDATE reminders SET message_row = ?1 WHERE message_row = ?2",
                    params![twin, id],
                )?;
                // The other's own labels, changes queued for them, and whether
                // rules and AI looked at it, stand.
                for table in [
                    "message_labels",
                    "label_pushes",
                    "label_checked",
                    "rules_checked",
                    "rule_runs",
                ] {
                    tx.execute(
                        &format!(
                            "UPDATE OR IGNORE {table} SET message_id = ?1 WHERE message_id = ?2"
                        ),
                        params![twin, id],
                    )?;
                }
                tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
            }
            (None, None) => {
                tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// The Graph ids of account `account_id`'s mail the server had in its
    /// inbox when last told, received from `from` up to `to` (Unix ms).
    pub fn inbox_remote_ids(&self, account_id: i64, from: i64, to: i64) -> Result<Vec<String>> {
        inbox_remote_ids_in(&self.conn, account_id, from, to)
    }

    /// How many `inbox_remote_ids` there are.
    pub fn inbox_count(&self, account_id: i64, from: i64, to: i64) -> Result<usize> {
        let count: i64 = self
            .conn
            .prepare_cached(
                "SELECT COUNT(*) FROM messages
                 WHERE date >= ?2 AND date < ?3 AND account_id = ?1 AND remote_place = 'inbox'
                   AND remote_id IS NOT NULL",
            )?
            .query_row(params![account_id, from, to], |r| r.get(0))?;
        Ok(usize::try_from(count).unwrap_or_default())
    }

    /// Whether message `id` is stored without its body (`Body::Missing`).
    pub fn body_missing(&self, id: i64) -> Result<bool> {
        body_missing_in(&self.conn, id)
    }

    /// The message of account `account_id` stored without its body
    /// (`Body::Missing`) that has Message-ID `message_id`, if it's the only
    /// one stored with it: of several, which one an email with it is can't
    /// be told.
    pub fn bodyless_message_id(&self, account_id: i64, message_id: &str) -> Result<Option<i64>> {
        let stored: Vec<(i64, bool)> = self
            .conn
            .prepare_cached(
                "SELECT id, body_missing FROM messages WHERE account_id = ?1 AND message_id = ?2
                 LIMIT 2",
            )?
            .query_map(params![account_id, message_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_>>()?;
        Ok(match stored[..] {
            [(id, true)] => Some(id),
            _ => None,
        })
    }

    /// The message stored with Graph id `remote_id`, if it's stored without
    /// its body (`Body::Missing`).
    pub fn bodyless_remote(&self, account_id: i64, remote_id: &str) -> Result<Option<i64>> {
        self.conn
            .prepare_cached(
                "SELECT id FROM messages
                 WHERE account_id = ?1 AND remote_id = ?2 AND body_missing != 0",
            )?
            .query_row(params![account_id, remote_id], |r| r.get(0))
            .optional()
    }

    /// The messages stored at UIDs of an IMAP mailbox without their bodies
    /// (`Body::Missing`): message id by UID.
    pub fn bodyless_uids(&self, account_id: i64, mailbox: &str) -> Result<HashMap<u32, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid, id FROM messages WHERE account_id = ?1 AND mailbox = ?2
                 AND uid IS NOT NULL AND body_missing != 0",
        )?;
        stmt.query_map(params![account_id, mailbox], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// UIDs stored for an IMAP mailbox.
    pub fn uids(&self, account_id: i64, mailbox: &str) -> Result<HashSet<u32>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid FROM messages WHERE account_id = ?1 AND mailbox = ?2 AND uid IS NOT NULL",
        )?;
        stmt.query_map(params![account_id, mailbox], |r| r.get(0))?
            .collect()
    }

    /// Drops the UIDs of an IMAP mailbox the server renumbered (UIDVALIDITY
    /// changed). Messages keep their state and are matched again by
    /// Message-ID when refetched.
    pub fn forget_uids(&self, account_id: i64, mailbox: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET uid = NULL WHERE account_id = ?1 AND mailbox = ?2",
            params![account_id, mailbox],
        )?;
        Ok(())
    }

    /// The server's current flags for a message in an IMAP mailbox. A local
    /// flag follows unless the user changed it and the change isn't pushed yet.
    /// (In SET, columns read their old values: `unread = remote_unread` means
    /// the user hasn't touched it.) Flags the server reported before change
    /// nothing, and aren't written again.
    pub fn observe_flags(
        &self,
        account_id: i64,
        mailbox: &str,
        uid: u32,
        unread: bool,
        flagged: bool,
    ) -> Result<()> {
        observe_flags_in(&self.conn, account_id, mailbox, uid, unread, flagged)
    }

    /// Header metadata for a message already stored. Flags-only updates
    /// (`reply_to: None`) leave the addresses alone. Returns whether it changed.
    pub fn observe_reply_to(&self, m: &Incoming) -> Result<bool> {
        observe_reply_to_in(&self.conn, m)
    }

    /// Messages that left the server's inbox (another client archived or
    /// deleted them). Where nothing local is pending, they become Done.
    pub fn observe_gone_uids(
        &mut self,
        account_id: i64,
        mailbox: &str,
        uids: &[u32],
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        for uid in uids {
            changed += tx.execute(
                "UPDATE messages SET
                    state = CASE WHEN changed_at = 0 AND state IN ('inbox', 'snoozed', 'aside')
                                 THEN 'done' ELSE state END,
                    remote_place = 'archive', mailbox = NULL, uid = NULL
                 WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3",
                params![account_id, mailbox, uid],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Graph's version of `observe_gone_uids`.
    pub fn observe_gone_remote(&self, account_id: i64, remote_id: &str) -> Result<usize> {
        observe_gone_remote_in(&self.conn, account_id, remote_id)
    }

    // ---- reading ----

    /// Every message, newest first (then in the order stored), without
    /// bodies. Drafts waiting in the outbox to be sent aren't listed.
    pub fn messages(&self) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages WHERE {LISTED} ORDER BY date DESC, id"
        ))?;
        stmt.query_map([], message_row)?.collect()
    }

    pub fn message(&self, id: i64) -> Result<Option<Message>> {
        message_in(&self.conn, id)
    }

    /// The Inbox's emails, and those a due reminder brought back to it, each
    /// with the rest of its conversation, wherever that's kept. Newest first.
    pub fn inbox_conversations(&self) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages
             WHERE {LISTED} AND (account_id, COALESCE(conversation, id)) IN (
                 SELECT account_id, COALESCE(conversation, id) FROM messages
                 WHERE state = 'inbox'
                    OR id IN (SELECT message_row FROM reminders WHERE state = 'due'))
             ORDER BY date DESC, id"
        ))?;
        stmt.query_map([], message_row)?.collect()
    }

    /// The conversation email `id` is part of, oldest first; empty if
    /// there's no such email.
    pub fn conversation(&self, id: i64) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM messages
             WHERE {LISTED} AND (id = ?1 OR (account_id, conversation) IN (
                 SELECT account_id, conversation FROM messages WHERE id = ?1))
             ORDER BY date, id"
        ))?;
        stmt.query_map([id], message_row)?.collect()
    }

    /// The Cc and Bcc entries of the email in `accounts`, as stored
    /// (display strings): the people copied on it.
    pub fn copied_in(&self, accounts: &[i64]) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT account_id, cc_list, bcc_list FROM messages")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (account, cc, bcc) = row?;
            if accounts.contains(&account) {
                out.extend(from_json(&cc));
                out.extend(from_json(&bcc));
            }
        }
        Ok(out)
    }

    pub fn content(&self, id: i64) -> Result<Option<Content>> {
        self.conn
            .query_row(
                "SELECT text_body, html_body, to_list, cc_list, attachments, bcc_list, invite, rsvp, reply_to_list,
                    body_missing
                 FROM messages WHERE id = ?1",
                [id],
                |r| {
                    Ok(Content {
                        reply_to: from_json(&r.get::<_, String>(8)?),
                        text: r.get(0)?,
                        html: r.get(1)?,
                        to: from_json(&r.get::<_, String>(2)?),
                        cc: from_json(&r.get::<_, String>(3)?),
                        bcc: from_json(&r.get::<_, String>(5)?),
                        attachments: attachments_from_json(&r.get::<_, String>(4)?),
                        invite: r.get(6)?,
                        rsvp: r.get(7)?,
                        body_missing: r.get(9)?,
                    })
                },
            )
            .optional()
    }

    /// Fills in the body of message `id`, stored without it
    /// (`Body::Missing`), from `m`, a fetch of it in full: its
    /// text and HTML, which the search index takes in, its attachments and
    /// invite as `m` has them, and its preview. Nothing else of it changes,
    /// so what the user changed (read, pinned, Done, filed) stays. Returns
    /// whether it was waiting for its body: one that has it is left as it is.
    /// `None` if it isn't stored, or isn't the email `m` is (`is_stored_as`):
    /// ids are given again once the newest message goes, so one deleted
    /// while its body downloaded can be another email by then.
    pub fn fill_in_body(&self, id: i64, m: &Incoming) -> Result<Option<bool>> {
        fill_in_body_in(&self.conn, id, m)
    }

    /// Fills in what a sync stored message `remote_id` of `account_id`
    /// without, as the server couldn't give it then: its `attachments` and
    /// the `invite` it carries, each where it's given (`Some`). No files,
    /// or no invite, is an answer too: what a listing told of them, which
    /// mail stored without its body shows till then (`Body::Missing`),
    /// goes. Nothing else of it changes, so what the user changed stays as
    /// it is. Returns whether any of it changed, or `None` if the message
    /// isn't stored.
    pub fn fill_in_remote(
        &self,
        account_id: i64,
        remote_id: &str,
        attachments: Option<&[Attachment]>,
        invite: Option<Option<&str>>,
    ) -> Result<Option<bool>> {
        let Some(before): Option<i64> = self
            .conn
            .prepare_cached(
                "SELECT content_rev FROM messages WHERE account_id = ?1 AND remote_id = ?2",
            )?
            .query_row(params![account_id, remote_id], |r| r.get(0))
            .optional()?
        else {
            return Ok(None);
        };
        let after: i64 = self
            .conn
            .prepare_cached(
                "UPDATE messages SET
                    attachments = CASE WHEN ?3 THEN ?4 ELSE attachments END,
                    invite = CASE WHEN ?5 THEN ?6 ELSE invite END,
                    content_rev = content_rev
                        + (CASE WHEN ?3 THEN ?4 ELSE attachments END IS NOT attachments
                           OR CASE WHEN ?5 THEN ?6 ELSE invite END IS NOT invite)
                 WHERE account_id = ?1 AND remote_id = ?2
                 RETURNING content_rev",
            )?
            .query_row(
                params![
                    account_id,
                    remote_id,
                    attachments.is_some(),
                    attachments.map(json),
                    invite.is_some(),
                    invite.flatten()
                ],
                |r| r.get(0),
            )?;
        Ok(Some(after != before))
    }

    /// Records the answer sent to the invite message `id` carries.
    pub fn set_rsvp(&self, id: i64, answer: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET rsvp = ?2 WHERE id = ?1",
            params![id, answer],
        )?;
        Ok(())
    }

    pub fn location(&self, id: i64) -> Result<Option<Location>> {
        self.conn
            .query_row(
                "SELECT account_id, remote_id, mailbox, uid, message_id, remote_place,
                    from_address, subject, date
                 FROM messages WHERE id = ?1",
                [id],
                |r| {
                    Ok(Location {
                        account_id: r.get(0)?,
                        remote_id: r.get(1)?,
                        mailbox: r.get(2)?,
                        uid: r.get(3)?,
                        message_id: r.get(4)?,
                        remote_place: parse_place(&r.get::<_, String>(5)?),
                        from_address: r.get(6)?,
                        subject: r.get(7)?,
                        date: r.get(8)?,
                    })
                },
            )
            .optional()
    }

    /// The key a message's kept attachments are under, made `fresh` the
    /// first time. `None` if the message is gone.
    pub fn files_key(&self, id: i64, fresh: &str) -> Result<Option<String>> {
        self.conn.execute(
            "UPDATE messages SET files_key = ?2 WHERE id = ?1 AND files_key IS NULL",
            params![id, fresh],
        )?;
        self.conn
            .query_row("SELECT files_key FROM messages WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
    }

    /// An account's messages with kept attachments: their ids and keys.
    pub fn files_keys(&self, account_id: i64) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, files_key FROM messages WHERE account_id = ?1 AND files_key IS NOT NULL",
        )?;
        stmt.query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    pub fn headers(&self, id: i64) -> Result<Option<Headers>> {
        self.conn
            .query_row(
                "SELECT message_id, refs, remote_id FROM messages WHERE id = ?1",
                [id],
                |r| {
                    Ok(Headers {
                        message_id: r.get(0)?,
                        references: r.get(1)?,
                        remote_id: r.get(2)?,
                    })
                },
            )
            .optional()
    }

    // ---- local changes ----

    /// Applies the user's change to one message; decisions about its sender
    /// are `decide`'s. Returns `None` if the message doesn't exist.
    ///
    /// Filed mail is listed in its home folder from now on, and no longer in
    /// the one it leaves; folder syncs keep it that way until the change is
    /// pushed (see `LEAVING` and `ARRIVING`).
    pub fn update(&mut self, id: i64, patch: &Patch, now: i64) -> Result<Option<Message>> {
        let tx = self.conn.transaction()?;
        let updated = Self::update_in(&tx, id, patch, now)?;
        tx.commit()?;
        Ok(updated)
    }

    /// `update`s several messages, all of them or none.
    pub fn update_all(&mut self, changes: &[(i64, Patch)], now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (id, patch) in changes {
            Self::update_in(&tx, *id, patch, now)?;
        }
        tx.commit()
    }

    /// `update`, in the caller's transaction.
    pub(crate) fn update_in(
        tx: &Connection,
        id: i64,
        patch: &Patch,
        now: i64,
    ) -> Result<Option<Message>> {
        let Some(before) = message_in(tx, id)? else {
            return Ok(None);
        };
        let mut m = before.clone();
        let (mut home, remote_folder): (Option<i64>, Option<i64>) = tx.query_row(
            "SELECT home_folder_id, remote_folder_id FROM messages WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut state = patch.state;
        if let Some(at) = patch.returned_at {
            m.returned_at = Some(at);
        }
        if let Some(folder_id) = patch.folder {
            let filed = filing(tx, m.account_id, folder_id)?;
            if filed == MessageState::Filed {
                home = Some(folder_id);
            }
            state = Some(filed);
        }
        if let Some(state) = state {
            m.state = state;
            // Snoozed without a time (`patch.snoozed_until`) is until someday.
            m.snoozed_until = None;
        }
        if m.state != MessageState::Aside {
            m.aside_at = None;
        } else if before.state != MessageState::Aside {
            m.aside_at = patch.aside_at.or(Some(now));
        }
        // Filed without a folder (an older undo): back where it was kept,
        // else wherever the server has it.
        if m.state == MessageState::Filed && home.is_none() {
            home = remote_folder;
        }
        m.folder = home.filter(|_| m.state == MessageState::Filed);
        if let Some(until) = patch.snoozed_until {
            m.snoozed_until = Some(until);
        }
        if let Some(unread) = patch.unread {
            m.unread = unread;
        }
        if let Some(pinned) = patch.pinned {
            m.pinned = pinned;
        }
        if let Some(priority) = patch.priority {
            m.priority = priority;
        }
        // A filed message is where the server has it if that's its home
        // folder, or it has none.
        tx.execute(
            "UPDATE messages SET state = ?2, snoozed_until = ?3, unread = ?4, pinned = ?5,
                priority = ?6, screening = ?7, home_folder_id = ?10,
                returned_at = ?11, aside_at = ?12,
                changed_at = CASE
                    WHEN remote_place = ?8 AND (?8 != 'folder' OR ?10 IS NULL OR remote_folder_id = ?10)
                         AND remote_unread = ?4 AND remote_pinned = ?5 THEN 0
                    WHEN state != ?2 OR home_folder_id IS NOT ?10 OR unread != ?4 OR pinned != ?5
                         THEN ?9
                    ELSE changed_at END
             WHERE id = ?1",
            params![
                id,
                state_str(m.state),
                m.snoozed_until,
                m.unread,
                m.pinned,
                m.priority,
                m.screening,
                place_str(m.state.place()),
                now,
                home,
                m.returned_at,
                m.aside_at,
            ],
        )?;
        if before.folder != m.folder {
            if let Some(left) = before.folder {
                tx.execute(
                    "DELETE FROM folder_members WHERE folder_id = ?1 AND message_id = ?2",
                    params![left, id],
                )?;
            }
            if let Some(home) = m.folder {
                // With its UID there if the server still has it there.
                tx.execute(
                    "INSERT INTO folder_members (folder_id, message_id, uid)
                     SELECT ?1, id, CASE WHEN mailbox = (SELECT remote_id FROM folders WHERE id = ?1)
                                         THEN uid END
                     FROM messages WHERE id = ?2
                     ON CONFLICT (folder_id, message_id) DO NOTHING",
                    params![home, id],
                )?;
            }
        }

        if (m.state, m.folder) != (before.state, before.folder) {
            Self::end_reminders_of(tx, id)?;
        }
        message_in(tx, id)
    }

    /// Snoozed messages whose time has come go back to the inbox, at the top
    /// (`returned_at`), or to Blocked if their sender was blocked meanwhile.
    /// The newest of each conversation is unread, for the conversation to
    /// show as such. Returns their ids.
    pub fn wake_snoozed(&self, now: i64) -> Result<Vec<i64>> {
        let tx = self.conn.unchecked_transaction()?;
        let over: Vec<(i64, i64)> = tx
            .prepare_cached(
                "SELECT id, snoozed_until FROM messages
                 WHERE state = 'snoozed' AND snoozed_until IS NOT NULL AND snoozed_until <= ?1",
            )?
            .query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        for (id, until) in over {
            shared::came_back(&tx, id, until)?;
        }
        let woken: Vec<(i64, i64, i64)> = tx
            .prepare_cached(&WAKE_SNOOZED)?
            .query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_>>()?;
        // By conversation, its newest: (date, id).
        let mut newest: HashMap<i64, (i64, i64)> = HashMap::new();
        for &(id, conversation, date) in &woken {
            let kept = newest.entry(conversation).or_insert((date, id));
            *kept = (*kept).max((date, id));
        }
        for (_, id) in newest.into_values() {
            tx.execute(
                "UPDATE messages SET unread = 1,
                    changed_at = CASE WHEN remote_unread = 1 THEN changed_at ELSE ?2 END
                 WHERE id = ?1",
                params![id, now],
            )?;
        }
        tx.commit()?;
        Ok(woken.into_iter().map(|(id, ..)| id).collect())
    }

    /// Files a sender's mail under `category`, now and as it arrives, in
    /// every account (Spark's Change category); `None` goes back to what each
    /// email's headers say. Returns the sender's category before, for undo.
    pub fn set_sender_category(
        &mut self,
        address: &str,
        category: Option<Category>,
    ) -> Result<Option<Category>> {
        let tx = self.conn.transaction()?;
        let before: Option<String> = tx
            .query_row(
                "SELECT category FROM sender_categories WHERE address = ?1",
                [address],
                |r| r.get(0),
            )
            .optional()?;
        set_sender_category_in(&tx, address, category.map(category_str))?;
        tx.commit()?;
        Ok(before.as_deref().map(parse_category))
    }

    /// The category the user filed a sender's mail under (`set_sender_category`),
    /// if they did.
    pub fn sender_category(&self, address: &str) -> Result<Option<Category>> {
        let category: Option<String> = self
            .conn
            .query_row(
                "SELECT category FROM sender_categories WHERE address = ?1",
                [address],
                |r| r.get(0),
            )
            .optional()?;
        Ok(category.as_deref().map(parse_category))
    }

    /// Mutes or unmutes a conversation (`Message::conversation`).
    pub fn set_muted(&self, conversation: i64, muted: bool) -> Result<()> {
        set_muted_in(&self.conn, conversation, muted)?;
        Ok(())
    }

    /// Local changes for an account that are at least `settle_ms` old (the
    /// undo window), oldest first.
    pub fn pending(&self, account_id: i64, now: i64, settle_ms: i64) -> Result<Vec<Pending>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{PENDING_SELECT} {PENDING_SETTLED}"))?;
        stmt.query_map(params![account_id, now - settle_ms], pending_row)?
            .collect()
    }

    /// Whether the account has local changes to push made after `after`
    /// (Unix ms), settled or not.
    pub fn has_pending_after(&self, account_id: i64, after: i64) -> Result<bool> {
        self.conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM messages
                     WHERE account_id = ?1 AND changed_at != 0 AND changed_at > ?2)",
            )?
            .query_row(params![account_id, after], |r| r.get(0))
    }

    /// A message as `pending` describes it, changed or not: for finding it
    /// on the server to delete it there.
    pub fn pending_for(&self, id: i64) -> Result<Option<Pending>> {
        self.conn
            .query_row(
                &format!("{PENDING_SELECT} WHERE m.id = ?1"),
                [id],
                pending_row,
            )
            .optional()
    }

    /// Forgets messages the server deleted for good. Returns how many went.
    pub fn remove_messages(&self, ids: &[i64]) -> Result<usize> {
        let mut removed = 0;
        for id in ids {
            removed += self
                .conn
                .execute("DELETE FROM messages WHERE id = ?1", [id])?;
        }
        Ok(removed)
    }

    /// Forgets the mail the server kept in a folder that was just emptied
    /// there: IMAP mail located in its mailbox, and Graph mail filed in it
    /// (or in Deleted Items, for the trash folder). Mail changed since the
    /// folder was emptied stays for the next sync to sort out. Returns how
    /// many went.
    pub fn forget_emptied(&self, folder_id: i64) -> Result<usize> {
        let Some(folder) = self.folder(folder_id)? else {
            return Ok(0);
        };
        let trash = folder.role == Some(FolderRole::Trash);
        self.conn.execute(
            "DELETE FROM messages
             WHERE account_id = ?1 AND changed_at = 0
               AND (mailbox = ?2
                    OR (remote_place = 'folder' AND remote_folder_id = ?3)
                    OR (?4 AND remote_place = 'trash'))",
            params![folder.account_id, folder.remote_id, folder.id, trash],
        )
    }

    /// Records that the server now matches `p`'s local side. If the user
    /// changed the message again meanwhile, it stays pending, also when the
    /// change took it back to where the server had it before the push.
    pub fn mark_pushed(&self, p: &Pending, at: Pushed) -> Result<()> {
        // Filed mail is in its home folder now, or stayed where it was.
        let remote_folder = match p.place {
            Place::Folder => p.folder.as_ref().map(|(id, _)| *id).or(p.remote_folder),
            _ => None,
        };
        self.conn.execute(
            "UPDATE messages SET remote_place = ?2, remote_unread = ?3, remote_pinned = ?4,
                mailbox = ?5, uid = ?6, remote_folder_id = (SELECT id FROM folders WHERE id = ?7),
                changed_at = CASE
                    WHEN ?2 = CASE state WHEN 'done' THEN 'archive' WHEN 'deleted' THEN 'trash'
                                         WHEN 'blocked' THEN 'blocked' WHEN 'filed' THEN 'folder'
                                         ELSE 'inbox' END
                         AND (?2 != 'folder' OR home_folder_id IS NULL OR home_folder_id IS ?7)
                         AND unread = ?3 AND pinned = ?4 THEN 0
                    WHEN changed_at = 0 THEN ?8
                    ELSE changed_at END
             WHERE id = ?1",
            params![
                p.id,
                place_str(p.place),
                p.unread,
                p.pinned,
                at.mailbox,
                at.uid,
                remote_folder,
                now_ms()
            ],
        )?;
        Ok(())
    }

    /// Gives up on pushing a change (the message is gone from the server):
    /// local state stays, and nothing is retried.
    pub fn drop_pending(&self, id: i64) -> Result<()> {
        self.conn
            .execute("UPDATE messages SET changed_at = 0 WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---- folders ----

    /// Makes `listed` (in the server's order) the account's folder list.
    /// Folders keep their ids, and their messages, from one listing to the
    /// next; ones the server no longer has go, with the mail only they held.
    /// Returns whether anything changed.
    pub fn replace_folders(&mut self, account_id: i64, listed: &[RemoteFolder]) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        for (position, f) in listed.iter().enumerate() {
            changed += tx.execute(
                "INSERT INTO folders (account_id, remote_id, parent_remote, name, role, selectable, position)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (account_id, remote_id) DO UPDATE SET
                    parent_remote = excluded.parent_remote, name = excluded.name,
                    role = excluded.role, selectable = excluded.selectable,
                    position = excluded.position
                 WHERE parent_remote IS NOT excluded.parent_remote OR name != excluded.name
                    OR role IS NOT excluded.role OR selectable != excluded.selectable
                    OR position != excluded.position",
                params![
                    account_id,
                    f.remote_id,
                    f.parent,
                    f.name,
                    f.role.map(FolderRole::as_str),
                    f.selectable,
                    position as i64
                ],
            )?;
        }
        let keep: HashSet<&str> = listed.iter().map(|f| f.remote_id.as_str()).collect();
        let stored: Vec<(i64, String)> = {
            let mut stmt = tx.prepare("SELECT id, remote_id FROM folders WHERE account_id = ?1")?;
            stmt.query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_>>()?
        };
        for (id, remote_id) in stored {
            if !keep.contains(remote_id.as_str()) {
                changed += forget_folder_in(&tx, id)?;
            }
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Every stored folder: accounts in order, each account's in the server's order.
    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {FOLDER_COLUMNS} FROM folders f
             JOIN accounts a ON a.id = f.account_id
             LEFT JOIN folders p ON p.account_id = f.account_id AND p.remote_id = f.parent_remote
             ORDER BY a.position, f.position"
        ))?;
        stmt.query_map([], folder_row)?.collect()
    }

    pub fn folder(&self, id: i64) -> Result<Option<Folder>> {
        self.conn
            .query_row(
                &format!(
                    "SELECT {FOLDER_COLUMNS} FROM folders f
                     LEFT JOIN folders p ON p.account_id = f.account_id AND p.remote_id = f.parent_remote
                     WHERE f.id = ?1"
                ),
                [id],
                folder_row,
            )
            .optional()
    }

    /// Records a finished sync of a folder's messages. Drafts synced tells
    /// which auto-drafts were deleted in another app.
    pub fn set_folder_synced(&self, folder_id: i64, sync_state: &str, at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET sync_state = ?2, synced_at = ?3 WHERE id = ?1",
            params![folder_id, sync_state, at],
        )?;
        automation::forget_gone_auto_drafts(&self.conn, folder_id)
    }

    /// The folder's messages by id.
    pub fn folder_member_ids(&self, folder_id: i64) -> Result<HashSet<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT message_id FROM folder_members WHERE folder_id = ?1")?;
        stmt.query_map([folder_id], |r| r.get(0))?.collect()
    }

    /// An IMAP folder's messages: message id by UID.
    pub fn folder_uids(&self, folder_id: i64) -> Result<HashMap<u32, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT uid, message_id FROM folder_members WHERE folder_id = ?1 AND uid IS NOT NULL",
        )?;
        stmt.query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// IMAP folders that hold a message, with its UID in each: where to find
    /// filed mail whose own location is unknown.
    pub fn member_locations(&self, message_id: i64) -> Result<Vec<(String, u32)>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.remote_id, fm.uid FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
             WHERE fm.message_id = ?1 AND fm.uid IS NOT NULL ORDER BY f.position",
        )?;
        stmt.query_map([message_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    pub fn has_message_id(&self, account_id: i64, message_id: &str) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE account_id = ?1 AND message_id = ?2)",
            params![account_id, message_id],
            |r| r.get(0),
        )
    }

    /// Stores a message a folder sync found, or notes that a stored one is
    /// in the folder. Mail found only in folders isn't in the inbox: the
    /// Archive folder's is Done, Trash's Deleted, any other's Filed there
    /// (its home folder).
    ///
    /// A stored message only moves into the folder (taking its location,
    /// state and flags) if the server doesn't have it in the inbox, nothing
    /// local is waiting, and, for IMAP, it has no other known location: a
    /// Gmail message is in every folder of its labels, and the first one
    /// found (or the one it was moved to from here) stays its location so
    /// syncs don't toggle it between them. Mail a pending change takes out
    /// of the folder isn't listed in it.
    pub fn add_folder_message(&mut self, folder_id: i64, m: &Incoming) -> Result<Added> {
        self.batch(|b| b.add_folder_message(folder_id, m))
    }

    /// Makes `members` (message ids, with IMAP UIDs) the folder's whole
    /// membership, except for mail a pending change files into the folder
    /// or takes out of it, and drafts saved here and not uploaded yet (the
    /// server can't list them). Returns how many messages left it.
    ///
    /// Members already listed with that UID (a folder sync's
    /// `add_folder_message` listed the mail it stored) aren't written
    /// again. A message given twice takes the UID given last.
    pub fn set_folder_members(
        &mut self,
        folder_id: i64,
        members: &[(i64, Option<u32>)],
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let wanted: HashSet<i64> = members.iter().map(|(id, _)| *id).collect();
        // Its members now: id, UID, and whether it's a draft waiting to upload.
        let before: Vec<(i64, Option<u32>, bool)> = {
            let mut stmt = tx.prepare(
                "SELECT message_id, uid, message_id IN (SELECT message_id FROM draft_uploads)
                 FROM folder_members WHERE folder_id = ?1",
            )?;
            stmt.query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_>>()?
        };
        let mut left = 0;
        for (id, ..) in before
            .iter()
            .filter(|(id, _, uploading)| !uploading && !wanted.contains(id))
        {
            left += tx.execute(
                &format!(
                    "DELETE FROM folder_members WHERE folder_id = ?1 AND message_id = ?2
                       AND NOT EXISTS (SELECT 1 FROM messages WHERE id = ?2 AND {ARRIVING})"
                ),
                params![folder_id, id],
            )?;
        }
        let listed: HashMap<i64, Option<u32>> =
            before.into_iter().map(|(id, uid, _)| (id, uid)).collect();
        let mut seen = HashSet::new();
        for (id, uid) in members.iter().rev() {
            if seen.insert(*id) && listed.get(id) != Some(uid) {
                add_member(&tx, folder_id, *id, *uid)?;
            }
        }
        tx.commit()?;
        Ok(left)
    }

    /// Graph's current flags for a stored message, followed where the user
    /// hasn't changed them (as in `observe_flags`).
    pub fn observe_remote_flags(
        &self,
        account_id: i64,
        remote_id: &str,
        unread: bool,
        flagged: bool,
    ) -> Result<()> {
        self.conn
            .prepare_cached(
                "UPDATE messages SET remote_unread = ?3, remote_pinned = ?4,
                    unread = CASE WHEN unread = remote_unread THEN ?3 ELSE unread END,
                    pinned = CASE WHEN pinned = remote_pinned THEN ?4 ELSE pinned END
                 WHERE account_id = ?1 AND remote_id = ?2
                   AND (remote_unread != ?3 OR remote_pinned != ?4)",
            )?
            .execute(params![account_id, remote_id, unread, flagged])?;
        Ok(())
    }

    /// The server renumbered an IMAP folder (UIDVALIDITY changed): its
    /// membership and the UIDs of messages located there are forgotten, to
    /// be found again by Message-ID.
    pub fn forget_folder_uids(&self, folder_id: i64) -> Result<()> {
        let Some(folder) = self.folder(folder_id)? else {
            return Ok(());
        };
        self.conn.execute(
            "DELETE FROM folder_members WHERE folder_id = ?1",
            [folder_id],
        )?;
        self.forget_uids(folder.account_id, &folder.remote_id)
    }

    /// A folder was renamed on the server. An IMAP rename also renames the
    /// folders nested in it (their names start with the old name), and
    /// moves the location of messages in them; Graph ids don't change.
    pub fn rename_folder(&mut self, folder_id: i64, remote_id: &str, name: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let (account_id, old): (i64, String) = tx.query_row(
            "SELECT account_id, remote_id FROM folders WHERE id = ?1",
            [folder_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        tx.execute(
            "UPDATE folders SET name = ?2 WHERE id = ?1",
            params![folder_id, name],
        )?;
        if old != remote_id {
            let mut renames = Vec::new();
            let subtree = folder_subtree(&tx, folder_id)?;
            let renamed = |r: &str| match r.strip_prefix(old.as_str()) {
                Some(rest) => format!("{remote_id}{rest}"),
                None => r.to_owned(),
            };
            let inside: HashSet<&str> = subtree.iter().map(|f| f.1.as_str()).collect();
            for (id, r, parent) in &subtree {
                let parent = parent.as_deref().map(|p| {
                    if inside.contains(p) {
                        renamed(p)
                    } else {
                        p.to_owned()
                    }
                });
                tx.execute(
                    "UPDATE folders SET remote_id = ?2, parent_remote = ?3 WHERE id = ?1",
                    params![id, renamed(r), parent],
                )?;
                tx.execute(
                    "UPDATE messages SET mailbox = ?3 WHERE account_id = ?1 AND mailbox = ?2",
                    params![account_id, r, renamed(r)],
                )?;
                renames.push((r.clone(), renamed(r)));
            }
            rules::folders_renamed(&tx, account_id, &renames)?;
        }
        tx.commit()
    }

    /// A folder was deleted on the server, with any nested in it: they go,
    /// with the mail only they held.
    pub fn remove_folder(&mut self, folder_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (id, ..) in folder_subtree(&tx, folder_id)?.into_iter().rev() {
            forget_folder_in(&tx, id)?;
        }
        tx.commit()
    }

    // ---- outbox ----

    /// Queues a draft (JSON owned by the caller) and copies of its files to
    /// send at `send_at`.
    pub fn queue_send(
        &mut self,
        account_id: i64,
        draft: &str,
        send_at: i64,
        files: &[OutboxFile],
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let id = queue_send_in(&tx, account_id, draft, send_at, files)?;
        tx.commit()?;
        Ok(id)
    }

    /// The files queued with a draft, in the order they were attached.
    pub fn outbox_files(&self, outbox_id: i64) -> Result<Vec<OutboxFile>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, mime, data FROM outbox_files WHERE outbox_id = ?1 ORDER BY position",
        )?;
        stmt.query_map([outbox_id], |r| {
            Ok(OutboxFile {
                name: r.get(0)?,
                mime: r.get(1)?,
                data: r.get(2)?,
            })
        })?
        .collect()
    }

    /// Every send in the queue, soonest first.
    pub fn outbox_sends(&self) -> Result<Vec<QueuedSend>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, account_id, draft, send_at, status = 'sending' FROM outbox
             ORDER BY send_at, id",
        )?;
        stmt.query_map([], |r| {
            Ok(QueuedSend {
                id: r.get(0)?,
                account_id: r.get(1)?,
                draft: r.get(2)?,
                send_at: r.get(3)?,
                sending: r.get(4)?,
            })
        })?
        .collect()
    }

    /// The sends that go out as soon as they can (in their undo time, being
    /// sent, or tried again), in the order they were queued: those not
    /// scheduled with Send Later.
    pub fn outbox_going(&self) -> Result<Vec<QueuedSend>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, account_id, draft, send_at, status = 'sending' FROM outbox
             WHERE json_extract(draft, '$.sendLater') IS NULL ORDER BY id",
        )?;
        stmt.query_map([], |r| {
            Ok(QueuedSend {
                id: r.get(0)?,
                account_id: r.get(1)?,
                draft: r.get(2)?,
                send_at: r.get(3)?,
                sending: r.get(4)?,
            })
        })?
        .collect()
    }

    /// The draft (JSON) of a send in the queue, being sent or not.
    pub fn outbox_draft(&self, id: i64) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT draft FROM outbox WHERE id = ?1", [id], |r| r.get(0))
            .optional()
    }

    /// Sends a scheduled message at `at` instead, or with `None` now (it's
    /// no longer scheduled). False once it's sending or gone.
    pub fn reschedule_send(&self, id: i64, at: Option<i64>, now: i64) -> Result<bool> {
        let changed = match at {
            Some(at) => self.conn.execute(
                "UPDATE outbox SET send_at = ?2,
                    draft = json_set(draft, '$.sendAt', ?2, '$.sendLater', json_object('key', 'custom', 'at', ?2))
                 WHERE id = ?1 AND status = 'queued'",
                params![id, at],
            )?,
            None => self.conn.execute(
                "UPDATE outbox SET send_at = ?2,
                    draft = json_remove(json_set(draft, '$.sendAt', ?2), '$.sendLater')
                 WHERE id = ?1 AND status = 'queued'",
                params![id, now],
            )?,
        };
        Ok(changed == 1)
    }

    /// A send still waiting in the queue: its account and draft (JSON).
    pub fn queued_send(&self, id: i64) -> Result<Option<(i64, String)>> {
        self.conn
            .query_row(
                "SELECT account_id, draft FROM outbox WHERE id = ?1 AND status = 'queued'",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    /// Cancels a queued send; false once sending has started or finished.
    pub fn cancel_send(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "DELETE FROM outbox WHERE id = ?1 AND status = 'queued'",
            [id],
        )? == 1)
    }

    /// Whether the account has mail queued to go out by `now`
    /// (`claim_due_sends` would claim some).
    pub fn has_due_sends(&self, account_id: i64, now: i64) -> Result<bool> {
        self.conn
            .prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM outbox
                     WHERE account_id = ?1 AND status = 'queued' AND send_at <= ?2)",
            )?
            .query_row(params![account_id, now], |r| r.get(0))
    }

    /// Takes the due drafts for an account, marking them as sending so they
    /// can no longer be cancelled.
    pub fn claim_due_sends(&mut self, account_id: i64, now: i64) -> Result<Vec<(i64, String)>> {
        let tx = self.conn.transaction()?;
        let due: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, draft FROM outbox
                 WHERE account_id = ?1 AND status = 'queued' AND send_at <= ?2 ORDER BY send_at",
            )?;
            stmt.query_map(params![account_id, now], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_>>()?
        };
        for (id, _) in &due {
            tx.execute("UPDATE outbox SET status = 'sending' WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(due)
    }

    /// The account's sends due by `now`, soonest first, to be tried one at a
    /// time (`claim_send`): the others stay queued meanwhile.
    pub fn due_sends(&self, account_id: i64, now: i64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM outbox
             WHERE account_id = ?1 AND status = 'queued' AND send_at <= ?2 ORDER BY send_at, id",
        )?;
        stmt.query_map(params![account_id, now], |r| r.get(0))?
            .collect()
    }

    /// Takes send `id` to try now from `account_id`, if it's still queued
    /// from there and due by `now`, marking it as sending so it can no
    /// longer be cancelled. Returns its draft (JSON).
    pub fn claim_send(&self, id: i64, account_id: i64, now: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "UPDATE outbox SET status = 'sending'
                 WHERE id = ?1 AND account_id = ?2 AND status = 'queued' AND send_at <= ?3
                 RETURNING draft",
                params![id, account_id, now],
                |r| r.get(0),
            )
            .optional()
    }

    /// Whether a try of send `id` is under way (`claim_send`).
    pub fn is_sending(&self, id: i64) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM outbox WHERE id = ?1 AND status = 'sending')",
            [id],
            |r| r.get(0),
        )
    }

    /// Puts a claimed draft back in the queue to try again at `send_at`.
    pub fn retry_send(&self, id: i64, send_at: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE outbox SET status = 'queued', send_at = ?2 WHERE id = ?1",
            params![id, send_at],
        )?;
        Ok(())
    }

    /// Puts send `id` back in the queue if a try of it was cut off before
    /// it was settled (it's still sending); one settled is left be.
    pub fn release_send(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE outbox SET status = 'queued' WHERE id = ?1 AND status = 'sending'",
            [id],
        )? == 1)
    }

    /// The draft is out (or failed for good): forget it.
    pub fn finish_send(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Puts drafts that were mid-send when the app stopped back in the queue.
    pub fn requeue_interrupted_sends(&self) -> Result<usize> {
        self.conn.execute(
            "UPDATE outbox SET status = 'queued' WHERE status = 'sending'",
            [],
        )
    }
}

impl Batch<'_> {
    /// `Store::add_incoming`, in the batch.
    pub fn add_incoming(&self, m: &Incoming, screen_new_senders: bool) -> Result<Added> {
        add_incoming_in(self.conn, m, screen_new_senders)
    }

    /// `Store::add_folder_message`, in the batch.
    pub fn add_folder_message(&self, folder_id: i64, m: &Incoming) -> Result<Added> {
        add_folder_message_in(self.conn, folder_id, m)
    }

    /// `Store::observe_flags`, in the batch.
    pub fn observe_flags(
        &self,
        account_id: i64,
        mailbox: &str,
        uid: u32,
        unread: bool,
        flagged: bool,
    ) -> Result<()> {
        observe_flags_in(self.conn, account_id, mailbox, uid, unread, flagged)
    }

    /// `Store::observe_reply_to`, in the batch.
    pub fn observe_reply_to(&self, m: &Incoming) -> Result<bool> {
        observe_reply_to_in(self.conn, m)
    }

    /// `Store::fill_in_body`, in the batch.
    pub fn fill_in_body(&self, id: i64, m: &Incoming) -> Result<Option<bool>> {
        fill_in_body_in(self.conn, id, m)
    }

    /// Whether storing `m` (`add_incoming`, `add_folder_message`) would
    /// fill in the body of the stored message it is: `m` came whole, and
    /// that message waits for its body (`fill_in_body`), as one the
    /// background download stored meanwhile does.
    pub fn fills_in(&self, m: &Incoming) -> Result<bool> {
        if m.body != Body::Whole {
            return Ok(false);
        }
        match find_stored(self.conn, m)? {
            Some(id) => Ok(body_missing_in(self.conn, id)? && is_stored_as(self.conn, id, m)?),
            None => Ok(false),
        }
    }

    /// `Store::has_remote_id`, in the batch.
    pub fn has_remote_id(&self, account_id: i64, remote_id: &str) -> Result<bool> {
        has_remote_id_in(self.conn, account_id, remote_id)
    }

    /// `add_incoming` for stored mail a listing of the server's inbox told
    /// of (its flags, `Body::Partial`), as the delta query tells of changes:
    /// flags follow the server where the user hasn't changed them, and it's
    /// in the inbox again unless a change of the user's waits. Returns
    /// whether that changed anything.
    pub fn observe_listed(&self, m: &Incoming) -> Result<bool> {
        let before = self.conn.total_changes();
        add_incoming_in(self.conn, m, false)?;
        Ok(self.conn.total_changes() != before)
    }

    /// `Store::inbox_remote_ids`, in the batch.
    pub fn inbox_remote_ids(&self, account_id: i64, from: i64, to: i64) -> Result<Vec<String>> {
        inbox_remote_ids_in(self.conn, account_id, from, to)
    }

    /// `Store::observe_gone_remote`, in the batch.
    pub fn observe_gone_remote(&self, account_id: i64, remote_id: &str) -> Result<usize> {
        observe_gone_remote_in(self.conn, account_id, remote_id)
    }

    /// The account's sync state (`Account::sync_state`) as the batch sees
    /// it; `None` if the account is gone.
    pub fn sync_state(&self, account_id: i64) -> Result<Option<String>> {
        self.conn
            .prepare_cached("SELECT sync_state FROM accounts WHERE id = ?1")?
            .query_row([account_id], |r| r.get(0))
            .optional()
    }

    /// `Store::set_sync_state`, in the batch: it commits with what the
    /// batch stores, or not at all.
    pub fn set_sync_state(&self, account_id: i64, sync_state: &str) -> Result<()> {
        set_sync_state_in(self.conn, account_id, sync_state)
    }
}

/// `Store::message`, in the caller's transaction.
fn message_in(conn: &Connection, id: i64) -> Result<Option<Message>> {
    conn.query_row(
        &format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = ?1"),
        [id],
        message_row,
    )
    .optional()
}

/// `Store::set_muted`, in the caller's transaction. Returns whether it
/// changed anything.
fn set_muted_in(conn: &Connection, conversation: i64, muted: bool) -> Result<bool> {
    let sql = if muted {
        "INSERT OR IGNORE INTO muted (conversation) VALUES (?1)"
    } else {
        "DELETE FROM muted WHERE conversation = ?1"
    };
    Ok(conn.execute(sql, [conversation])? > 0)
}

/// `Store::set_sender_category`, in the caller's transaction.
fn set_sender_category_in(conn: &Connection, address: &str, category: Option<&str>) -> Result<()> {
    match category {
        Some(category) => conn.execute(
            "INSERT INTO sender_categories (address, category) VALUES (?1, ?2)
             ON CONFLICT (address) DO UPDATE SET category = excluded.category",
            params![address, category],
        )?,
        None => conn.execute(
            "DELETE FROM sender_categories WHERE address = ?1",
            [address],
        )?,
    };
    conn.execute(
        "UPDATE messages SET category = COALESCE(?2, auto_category, category)
         WHERE from_address = ?1",
        params![address, category],
    )?;
    Ok(())
}

/// `Store::set_sync_state`, in the caller's transaction.
fn set_sync_state_in(conn: &Connection, id: i64, sync_state: &str) -> Result<()> {
    conn.prepare_cached("UPDATE accounts SET sync_state = ?2 WHERE id = ?1")?
        .execute(params![id, sync_state])?;
    Ok(())
}

/// `Store::add_incoming`, in the caller's transaction.
fn add_incoming_in(conn: &Connection, m: &Incoming, screen_new_senders: bool) -> Result<Added> {
    let added = add_to_inbox(conn, m, screen_new_senders)?;
    observe_labels_in(conn, &added, m)?;
    Ok(added)
}

/// What the server says of the labels on `m`, just stored as `added`.
fn observe_labels_in(conn: &Connection, added: &Added, m: &Incoming) -> Result<()> {
    if let Some(on_server) = &m.labels {
        let (Added::New(id) | Added::Known(id)) = added;
        labels::observe(conn, *id, on_server, matches!(added, Added::New(_)))?;
    }
    Ok(())
}

/// `add_incoming_in`, but for the message's labels.
fn add_to_inbox(conn: &Connection, m: &Incoming, screen_new_senders: bool) -> Result<Added> {
    if let Some(id) = find_stored(conn, m)? {
        refresh_reply_to(conn, id, m)?;
        refresh_unsubscribe(conn, id, m)?;
        if m.body == Body::Whole {
            fill_in_body_in(conn, id, m)?;
        }
        let (dirty, folder_only, from_address): (bool, bool, String) = conn
            .prepare_cached(
                "SELECT changed_at != 0, folder_only, from_address FROM messages WHERE id = ?1",
            )?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        // First seen by a folder sync (Gmail's All Mail has inbox mail
        // too): it arrives now, as if it were new. By its stored sender
        // when `m` is only its flags, as the inbox reconcile lists it.
        if folder_only && !dirty {
            let sender;
            let arriving = if m.from_address.is_empty() {
                sender = Incoming {
                    from_address,
                    ..Default::default()
                };
                &sender
            } else {
                m
            };
            let (state, screening) = gatekeeper::arrival(conn, arriving, screen_new_senders)?;
            conn.prepare_cached(
                "UPDATE messages SET
                    remote_id = COALESCE(?2, remote_id), mailbox = ?3, uid = ?4,
                    unread = ?5, pinned = ?6, state = ?7, screening = ?8, folder_only = 0,
                    remote_place = 'inbox', remote_folder_id = NULL,
                    remote_unread = ?5, remote_pinned = ?6, changed_at = ?9
                 WHERE id = ?1",
            )?
            .execute(params![
                id,
                m.remote_id,
                m.mailbox,
                m.uid,
                m.unread,
                m.flagged,
                state_str(state),
                screening,
                arrival_change(state)
            ])?;
            shared::arrived(conn, id)?;
            unpark_conversation(conn, id)?;
            return Ok(Added::New(id));
        }
        // Flags follow the server where the user hasn't changed them;
        // the place does if nothing local is waiting at all (mail
        // moved back to the inbox elsewhere, even out of Blocked). A
        // copy as stored already isn't written again: with the server's
        // flags unchanged, the local ones stay as they are too.
        conn.prepare_cached(
            "UPDATE messages SET
                remote_id = COALESCE(?2, remote_id), mailbox = ?3, uid = ?4,
                unread = CASE WHEN unread = remote_unread THEN ?5 ELSE unread END,
                pinned = CASE WHEN pinned = remote_pinned THEN ?6 ELSE pinned END,
                state = CASE WHEN ?7 = 0 AND state IN ('done', 'deleted', 'filed', 'blocked') THEN 'inbox' ELSE state END,
                remote_place = 'inbox', remote_folder_id = NULL,
                remote_unread = ?5, remote_pinned = ?6, folder_only = 0
             WHERE id = ?1
               AND NOT (remote_id IS COALESCE(?2, remote_id) AND mailbox IS ?3 AND uid IS ?4
                        AND remote_unread = ?5 AND remote_pinned = ?6
                        AND (?7 != 0 OR state NOT IN ('done', 'deleted', 'filed', 'blocked'))
                        AND remote_place = 'inbox' AND remote_folder_id IS NULL
                        AND folder_only = 0)",
        )?
        .execute(params![id, m.remote_id, m.mailbox, m.uid, m.unread, m.flagged, dirty])?;
        return Ok(Added::Known(id));
    }

    let (state, screening) = gatekeeper::arrival(conn, m, screen_new_senders)?;
    let id = insert_message(conn, m, state, screening, Place::Inbox)?;
    conn.prepare_cached("UPDATE messages SET changed_at = ?2 WHERE id = ?1")?
        .execute(params![id, arrival_change(state)])?;
    shared::arrived(conn, id)?;
    unpark_conversation(conn, id)?;
    Ok(Added::New(id))
}

/// New mail arrived in the inbox as message `id`: if its conversation was
/// snoozed or set aside, all of it comes back with it, instead of being left
/// behind there or coming back again later. Not for mail waiting in the
/// Gatekeeper, the user's own, automatic replies, or older mail a sync finds
/// late.
fn unpark_conversation(conn: &Connection, id: i64) -> Result<()> {
    let (from, subject, auto_reply): (String, String, bool) = conn
        .prepare_cached("SELECT from_address, subject, auto_reply FROM messages WHERE id = ?1")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if auto_reply || reminders::is_automatic(&from, &subject) {
        return Ok(());
    }
    let mut unpark = conn.prepare_cached(
        "UPDATE messages SET state = 'inbox', snoozed_until = NULL, aside_at = NULL
         FROM (SELECT id, account_id, conversation, date FROM messages
               WHERE id = ?1 AND state = 'inbox' AND screening = 0
                 AND from_address NOT IN (SELECT email FROM accounts)) AS new
         WHERE messages.account_id = new.account_id AND messages.conversation = new.conversation
           AND messages.state IN ('snoozed', 'aside')
           AND NOT EXISTS (SELECT 1 FROM messages later
                           WHERE later.account_id = new.account_id
                             AND later.conversation = new.conversation
                             AND later.state IN ('snoozed', 'aside') AND later.date > new.date)
         RETURNING id, (SELECT date FROM messages WHERE id = ?1)",
    )?;
    let back: Vec<(i64, i64)> = unpark
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    for (id, at) in back {
        shared::came_back(conn, id, at)?;
    }
    Ok(())
}

/// `Store::add_folder_message`, in the caller's transaction.
fn add_folder_message_in(conn: &Connection, folder_id: i64, m: &Incoming) -> Result<Added> {
    let role: Option<String> = conn
        .prepare_cached("SELECT role FROM folders WHERE id = ?1")?
        .query_row([folder_id], |r| r.get(0))?;
    // On Gmail one of the user's labels is a mailbox too. Mail in it isn't
    // filed there: out of the inbox, it's archived with the label on.
    let label = labels::label_of_folder(conn, folder_id)?;
    let (state, place) = match label {
        Some(_) => (MessageState::Done, Place::Archive),
        None => FolderRole::placement(role.as_deref().and_then(FolderRole::parse)),
    };
    let home = (place == Place::Folder).then_some(folder_id);
    let added = if let Some(id) = find_stored(conn, m)? {
        refresh_reply_to(conn, id, m)?;
        refresh_unsubscribe(conn, id, m)?;
        if m.body == Body::Whole {
            fill_in_body_in(conn, id, m)?;
        }
        type At = (bool, String, Option<String>, Option<i64>);
        let (dirty, remote_place, mailbox, remote_folder): At = conn
            .prepare_cached(
                "SELECT changed_at != 0, remote_place, mailbox, remote_folder_id
                 FROM messages WHERE id = ?1",
            )?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        // Mail known from a label's mailbox alone goes to the folder it's
        // in, and a label's mailbox takes none from the folder it's in.
        let here = m.uid.is_none() || mailbox.is_none() || mailbox == m.mailbox;
        let claim = !dirty
            && remote_place != "inbox"
            && match label {
                Some(_) => here && (remote_place != "folder" || remote_folder == Some(folder_id)),
                None => {
                    here || match &mailbox {
                        Some(mailbox) => labels::in_label(conn, m.account_id, mailbox)?,
                        None => false,
                    }
                }
            };
        if claim {
            if let (Some(mailbox), Some(uid)) = (&m.mailbox, m.uid) {
                // A stale row holding this location would break the unique index.
                conn.prepare_cached(
                    "UPDATE messages SET mailbox = NULL, uid = NULL
                     WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3 AND id != ?4",
                )?
                .execute(params![m.account_id, mailbox, uid, id])?;
            }
            // Not written again if it's there already, as the server has it.
            conn.prepare_cached(
                "UPDATE messages SET remote_id = COALESCE(?2, remote_id), mailbox = ?3, uid = ?4,
                    state = ?5, unread = ?6, pinned = ?7,
                    remote_place = ?8, remote_unread = ?6, remote_pinned = ?7,
                    home_folder_id = COALESCE(?9, home_folder_id), remote_folder_id = ?9
                 WHERE id = ?1
                   AND NOT (remote_id IS COALESCE(?2, remote_id) AND mailbox IS ?3 AND uid IS ?4
                            AND state = ?5 AND unread = ?6 AND pinned = ?7
                            AND remote_place = ?8 AND remote_unread = ?6 AND remote_pinned = ?7
                            AND home_folder_id IS COALESCE(?9, home_folder_id)
                            AND remote_folder_id IS ?9)",
            )?
            .execute(params![
                id,
                m.remote_id,
                m.mailbox,
                m.uid,
                state_str(state),
                m.unread,
                m.flagged,
                place_str(place),
                home
            ])?;
        }
        Added::Known(id)
    } else {
        let id = insert_message(conn, m, state, false, place)?;
        conn.prepare_cached(
            "UPDATE messages SET folder_only = 1, home_folder_id = ?2, remote_folder_id = ?2
             WHERE id = ?1",
        )?
        .execute(params![id, home])?;
        Added::New(id)
    };
    let id = match added {
        Added::New(id) | Added::Known(id) => id,
    };
    add_member(conn, folder_id, id, m.uid)?;
    observe_labels_in(conn, &added, m)?;
    if role.as_deref() == Some(FolderRole::Sent.as_str()) {
        gatekeeper::sent(conn, id)?;
    }
    Ok(added)
}

/// `Store::observe_flags`. With the server's flags as last seen, the local
/// ones stay as they are too, so the row isn't written.
fn observe_flags_in(
    conn: &Connection,
    account_id: i64,
    mailbox: &str,
    uid: u32,
    unread: bool,
    flagged: bool,
) -> Result<()> {
    conn.prepare_cached(
        "UPDATE messages SET remote_unread = ?4, remote_pinned = ?5,
            unread = CASE WHEN unread = remote_unread THEN ?4 ELSE unread END,
            pinned = CASE WHEN pinned = remote_pinned THEN ?5 ELSE pinned END
         WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3
           AND (remote_unread != ?4 OR remote_pinned != ?5)",
    )?
    .execute(params![account_id, mailbox, uid, unread, flagged])?;
    Ok(())
}

/// `Store::observe_reply_to`.
fn observe_reply_to_in(conn: &Connection, m: &Incoming) -> Result<bool> {
    match find_stored(conn, m)? {
        Some(id) => refresh_reply_to(conn, id, m),
        None => Ok(false),
    }
}

/// `Store::observe_gone_remote`.
fn observe_gone_remote_in(conn: &Connection, account_id: i64, remote_id: &str) -> Result<usize> {
    conn.prepare_cached(
        "UPDATE messages SET
            state = CASE WHEN changed_at = 0 AND state IN ('inbox', 'snoozed', 'aside')
                         THEN 'done' ELSE state END,
            remote_place = CASE WHEN remote_place = 'inbox' THEN 'archive' ELSE remote_place END
         WHERE account_id = ?1 AND remote_id = ?2",
    )?
    .execute(params![account_id, remote_id])
}

/// The stored copy of a fetched message: by its Graph id, which never
/// changes (a copy in Sent Items has its own); else by IMAP mailbox and UID,
/// or failing those its Message-ID (it may have moved and come back with a
/// new UID): the newest with it and `m`'s sender and subject (`same_head`),
/// else the newest. But not one stored without its body that has another
/// sender or subject: `m` is a changed copy of it sent again with its
/// Message-ID, an email of its own, and taking it for the stored one would
/// fill in the wrong body, and move that one to its UID.
fn find_stored(conn: &Connection, m: &Incoming) -> Result<Option<i64>> {
    if let Some(remote_id) = &m.remote_id {
        return conn
            .prepare_cached("SELECT id FROM messages WHERE account_id = ?1 AND remote_id = ?2")?
            .query_row(params![m.account_id, remote_id], |r| r.get(0))
            .optional();
    }
    let by_location = if let (Some(mailbox), Some(uid)) = (&m.mailbox, m.uid) {
        conn.prepare_cached(
            "SELECT id FROM messages WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3",
        )?
        .query_row(params![m.account_id, mailbox, uid], |r| r.get(0))
        .optional()?
    } else {
        None
    };
    match (by_location, &m.message_id) {
        (Some(id), _) => Ok(Some(id)),
        (None, Some(message_id)) => {
            let stored: Vec<(i64, bool, bool)> = conn
                .prepare_cached(
                    "SELECT id, body_missing, from_address, subject FROM messages
                     WHERE account_id = ?1 AND message_id = ?2 ORDER BY date DESC, id DESC",
                )?
                .query_map(params![m.account_id, message_id], |r| {
                    let head = same_head(m, &r.get::<_, String>(2)?, &r.get::<_, String>(3)?);
                    Ok((r.get(0)?, r.get(1)?, head))
                })?
                .collect::<Result<_>>()?;
            let same = stored.iter().find(|(_, _, head)| *head);
            let whole = || stored.iter().find(|(_, body_missing, _)| !body_missing);
            Ok(same.or_else(whole).map(|(id, ..)| *id))
        }
        (None, None) => Ok(None),
    }
}

/// Whether `m` has sender `from_address` and subject `subject`, as an email
/// stored with them does: a copy of it can't change them, though a changed
/// one sent again with its Message-ID can. `m` with neither (its flags, a
/// Message-ID) can't be told apart, so it's taken to be it.
fn same_head(m: &Incoming, from_address: &str, subject: &str) -> bool {
    (m.from_address.is_empty() && m.subject.is_empty())
        || (m.from_address.eq_ignore_ascii_case(from_address) && m.subject == subject)
}

/// Whether stored message `id` is the email `m`, fetched from the server,
/// is: of its account, and with its Graph id if it has one, else with its
/// Message-ID (where both have one), sender and subject (`same_head`).
fn is_stored_as(conn: &Connection, id: i64, m: &Incoming) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT account_id, remote_id, message_id, from_address, subject
             FROM messages WHERE id = ?1",
        )?
        .query_row([id], |r| {
            let remote_id: Option<String> = r.get(1)?;
            let message_id: Option<String> = r.get(2)?;
            Ok(r.get::<_, i64>(0)? == m.account_id
                && match &m.remote_id {
                    Some(remote) => remote_id.as_ref() == Some(remote),
                    None => {
                        remote_id.is_none()
                            && (message_id.is_none()
                                || m.message_id.is_none()
                                || message_id == m.message_id)
                            && same_head(m, &r.get::<_, String>(3)?, &r.get::<_, String>(4)?)
                    }
                })
        })
        .optional()?
        .unwrap_or(false))
}

/// Lists a message in a folder, with its UID there, unless a pending change
/// takes it out of that folder.
fn add_member(conn: &Connection, folder_id: i64, message_id: i64, uid: Option<u32>) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO folder_members (folder_id, message_id, uid)
         SELECT ?1, id, ?3 FROM messages WHERE id = ?2 AND NOT ({LEAVING})
         ON CONFLICT (folder_id, message_id) DO UPDATE SET uid = excluded.uid
            WHERE folder_members.uid IS NOT excluded.uid"
    ))?
    .execute(params![folder_id, message_id, uid])?;
    Ok(())
}

/// What filing a message of `account_id` into a folder makes it: Done for
/// the Archive folder, Deleted for Trash, else Filed. An error worded for
/// the user if it can't go there.
fn filing(conn: &Connection, account_id: i64, folder_id: i64) -> Result<MessageState> {
    let folder: Option<(i64, Option<String>, bool)> = conn
        .query_row(
            "SELECT account_id, role, selectable FROM folders WHERE id = ?1",
            [folder_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((owner, role, selectable)) = folder else {
        return Err(refused("That folder is gone."));
    };
    if owner != account_id {
        return Err(refused(
            "An email can only be moved to a folder of its own account.",
        ));
    }
    if !selectable {
        return Err(refused("That folder only holds other folders."));
    }
    Ok(FolderRole::placement(role.as_deref().and_then(FolderRole::parse)).0)
}

/// A change the store won't make, as a constraint error worded for the user.
fn refused(why: &str) -> Error {
    Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
        Some(why.to_owned()),
    )
}

/// `changed_at` for mail arriving in the inbox as `state`: mail from a
/// blocked sender has to move to the Blocked folder.
fn arrival_change(state: MessageState) -> i64 {
    if state == MessageState::Blocked {
        now_ms()
    } else {
        0
    }
}

/// `Store::inbox_remote_ids`, in the caller's transaction.
fn inbox_remote_ids_in(
    conn: &Connection,
    account_id: i64,
    from: i64,
    to: i64,
) -> Result<Vec<String>> {
    conn.prepare_cached(
        "SELECT remote_id FROM messages
         WHERE date >= ?2 AND date < ?3 AND account_id = ?1 AND remote_place = 'inbox'
           AND remote_id IS NOT NULL",
    )?
    .query_map(params![account_id, from, to], |r| r.get(0))?
    .collect()
}

/// `Store::has_remote_id`, in the caller's transaction.
fn has_remote_id_in(conn: &Connection, account_id: i64, remote_id: &str) -> Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE account_id = ?1 AND remote_id = ?2)",
    )?
    .query_row(params![account_id, remote_id], |r| r.get(0))
}

/// `Store::body_missing`, in the caller's transaction.
fn body_missing_in(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT body_missing FROM messages WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?
        .unwrap_or(false))
}

/// `Store::fill_in_body`. Only a message fetched whole fills it in: not
/// one fetched without its body, nor its flags or a few of its headers.
fn fill_in_body_in(conn: &Connection, id: i64, m: &Incoming) -> Result<Option<bool>> {
    if !is_stored_as(conn, id, m)? {
        return Ok(None);
    }
    if m.body != Body::Whole {
        return Ok(Some(false));
    }
    Ok(Some(
        conn.prepare_cached(
            "UPDATE messages SET text_body = ?2, html_body = ?3, attachments = ?4, invite = ?5,
                snippet = CASE WHEN ?6 = '' THEN snippet ELSE ?6 END, body_missing = 0,
                sign_in_code = ?7, content_rev = content_rev + 1
             WHERE id = ?1 AND body_missing != 0",
        )?
        .execute(params![
            id,
            m.text,
            m.html,
            json(&m.attachments),
            m.invite,
            m.snippet,
            m.sign_in_code
        ])? > 0,
    ))
}

/// Full header fetches refresh reply addresses; flags-only fetches leave them alone.
fn refresh_reply_to(conn: &Connection, id: i64, m: &Incoming) -> Result<bool> {
    let Some(recipients) = &m.reply_to else {
        return Ok(false);
    };
    Ok(conn
        .prepare_cached(
            "UPDATE messages SET reply_to_list = ?2 WHERE id = ?1 AND reply_to_list != ?2",
        )?
        .execute(params![id, json(recipients)])?
        > 0)
}

/// Fetches that read `List-Unsubscribe` refresh whether the message can be
/// unsubscribed from, as it may have been stored before that was kept.
fn refresh_unsubscribe(conn: &Connection, id: i64, m: &Incoming) -> Result<()> {
    if let Some(unsubscribe) = m.unsubscribe {
        conn.prepare_cached(
            "UPDATE messages SET unsubscribe = ?2 WHERE id = ?1 AND unsubscribe IS NOT ?2",
        )?
        .execute(params![id, unsubscribe])?;
    }
    Ok(())
}

fn insert_message(
    conn: &Connection,
    m: &Incoming,
    state: MessageState,
    screening: bool,
    place: Place,
) -> Result<i64> {
    conn.prepare_cached(
        "INSERT INTO messages (
            account_id, remote_id, mailbox, uid, message_id, thread_id, in_reply_to, refs,
            from_name, from_address, to_list, cc_list, subject, snippet, date,
            text_body, html_body, attachments, category, state, unread, pinned, screening,
            remote_place, remote_unread, remote_pinned, bcc_list, invite, reply_to_list,
            auto_category, body_missing, unsubscribe, sign_in_code, auto_reply)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                 ?16, ?17, ?18,
                 -- The sender's category if the user chose one, else what its headers say.
                 COALESCE((SELECT category FROM sender_categories WHERE address = ?10), ?19),
                 ?20, ?21, ?22, ?23, ?24, ?21, ?22, ?25, ?26, ?27, ?19, ?28, ?29, ?30, ?31)",
    )?
    .execute(params![
        m.account_id,
        m.remote_id,
        m.mailbox,
        m.uid,
        m.message_id,
        m.thread_id,
        m.in_reply_to,
        m.references,
        m.from_name,
        m.from_address,
        json(&m.to),
        json(&m.cc),
        m.subject,
        m.snippet,
        m.date,
        m.text,
        m.html,
        json(&m.attachments),
        category_str(m.category),
        state_str(state),
        m.unread,
        m.flagged,
        screening,
        place_str(place),
        json(&m.bcc),
        m.invite,
        json(m.reply_to.as_deref().unwrap_or_default()),
        m.body == Body::Missing,
        m.unsubscribe,
        m.sign_in_code,
        m.auto_reply,
    ])?;
    let id = conn.last_insert_rowid();
    let threading = conversations::Threading {
        message_id: m.message_id.as_deref(),
        in_reply_to: m.in_reply_to.as_deref(),
        references: m.references.as_deref(),
        thread_id: m.thread_id.as_deref(),
        subject: &m.subject,
    };
    let (conversation, merged) = conversations::link(conn, id, m.account_id, &threading)?;
    // A muted conversation stays muted when mail joins it to another.
    for from in merged {
        if conn.execute("DELETE FROM muted WHERE conversation = ?1", [from])? > 0 {
            conn.execute(
                "INSERT OR IGNORE INTO muted (conversation) VALUES (?1)",
                [conversation],
            )?;
        }
    }
    priority::arrived(conn, id)?;
    Ok(id)
}

/// `Store::queue_send`, in a transaction the caller commits.
fn queue_send_in(
    conn: &Connection,
    account_id: i64,
    draft: &str,
    send_at: i64,
    files: &[OutboxFile],
) -> Result<i64> {
    conn.execute(
        "INSERT INTO outbox (account_id, draft, send_at) VALUES (?1, ?2, ?3)",
        params![account_id, draft, send_at],
    )?;
    let id = conn.last_insert_rowid();
    for (position, f) in files.iter().enumerate() {
        conn.execute(
            "INSERT INTO outbox_files (outbox_id, position, name, mime, data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, position as i64, f.name, f.mime, f.data],
        )?;
    }
    Ok(id)
}

/// Drops a folder (already gone from the server). Filed mail it held and
/// nothing else did goes with it, as the server deleted that mail too; but
/// not on Gmail, where a label's mail stays in All Mail. Messages it was the
/// location of lose that location; Done and Deleted mail stays.
fn forget_folder_in(conn: &Connection, folder_id: i64) -> Result<usize> {
    conn.execute(
        "DELETE FROM messages
         WHERE id IN (SELECT message_id FROM folder_members WHERE folder_id = ?1)
           AND remote_place = 'folder' AND changed_at = 0
           AND (SELECT kind FROM accounts WHERE id = messages.account_id) != 'gmail'
           AND (mailbox IS NULL OR mailbox = (SELECT remote_id FROM folders WHERE id = ?1))
           AND NOT EXISTS (SELECT 1 FROM folder_members o
                           WHERE o.message_id = messages.id AND o.folder_id != ?1)",
        [folder_id],
    )?;
    conn.execute(
        "UPDATE messages SET mailbox = NULL, uid = NULL
         WHERE (account_id, mailbox) = (SELECT account_id, remote_id FROM folders WHERE id = ?1)",
        [folder_id],
    )?;
    conn.execute("DELETE FROM folders WHERE id = ?1", [folder_id])
}

/// A folder and everything nested under it, as (id, remote id, parent remote id).
fn folder_subtree(conn: &Connection, folder_id: i64) -> Result<Vec<(i64, String, Option<String>)>> {
    let account_id: i64 = conn.query_row(
        "SELECT account_id FROM folders WHERE id = ?1",
        [folder_id],
        |r| r.get(0),
    )?;
    let mut stmt =
        conn.prepare("SELECT id, remote_id, parent_remote FROM folders WHERE account_id = ?1")?;
    let all: Vec<(i64, String, Option<String>)> = stmt
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_>>()?;
    let mut subtree: Vec<(i64, String, Option<String>)> =
        all.iter().filter(|f| f.0 == folder_id).cloned().collect();
    let mut i = 0;
    while i < subtree.len() {
        let parent = subtree[i].1.clone();
        subtree.extend(
            all.iter()
                .filter(|f| f.2.as_deref() == Some(parent.as_str()))
                .cloned(),
        );
        i += 1;
    }
    Ok(subtree)
}

fn folder_row(r: &Row) -> Result<Folder> {
    Ok(Folder {
        id: r.get(0)?,
        account_id: r.get(1)?,
        remote_id: r.get(2)?,
        parent_id: r.get(3)?,
        name: r.get(4)?,
        role: r
            .get::<_, Option<String>>(5)?
            .as_deref()
            .and_then(FolderRole::parse),
        selectable: r.get(6)?,
        sync_state: r.get(7)?,
        synced_at: r.get(8)?,
    })
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn account_row(r: &Row) -> Result<Account> {
    Ok(Account {
        id: r.get(0)?,
        kind: AccountKind::parse(&r.get::<_, String>(1)?),
        email: r.get(2)?,
        name: r.get(3)?,
        label: r.get(4)?,
        color: r.get(5)?,
        config: r.get(6)?,
        sync_state: r.get(7)?,
    })
}

fn message_row(r: &Row) -> Result<Message> {
    let attachments = attachments_from_json(&r.get::<_, String>(14)?);
    Ok(Message {
        id: r.get(0)?,
        account_id: r.get(1)?,
        category: parse_category(&r.get::<_, String>(2)?),
        state: parse_state(&r.get::<_, String>(3)?),
        snoozed_until: r.get(4)?,
        unread: r.get(5)?,
        pinned: r.get(6)?,
        priority: r.get(7)?,
        screening: r.get(8)?,
        from_name: r.get(9)?,
        from_address: r.get(10)?,
        reply_to: from_json(&r.get::<_, String>(19)?),
        subject: r.get(11)?,
        snippet: r.get(12)?,
        date: r.get(13)?,
        attachment: attachments.into_iter().next().map(|a| a.name),
        folders: r
            .get::<_, Option<String>>(15)?
            .map(|ids| ids.split(',').filter_map(|id| id.parse().ok()).collect())
            .unwrap_or_default(),
        folder: r.get(16)?,
        to: from_json(&r.get::<_, String>(17)?),
        conversation: r.get(18)?,
        returned_at: r.get(20)?,
        muted: r.get(21)?,
        reminder: match (r.get(22)?, r.get(23)?) {
            (Some(id), Some(at)) => Some(DueReminder { id, at }),
            _ => None,
        },
        invite_kind: r.get(24)?,
        auto_label: r
            .get::<_, Option<String>>(25)?
            .as_deref()
            .and_then(AutoLabel::parse),
        auto_draft: r.get(26)?,
        content_rev: r.get(27)?,
        unsubscribe: r.get(28)?,
        sign_in_code: r.get(29)?,
        aside_at: r.get(30)?,
        labels: r
            .get::<_, Option<String>>(31)?
            .map(|ids| ids.split(',').filter_map(|id| id.parse().ok()).collect())
            .unwrap_or_default(),
    })
}

fn json<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data serializes")
}

fn from_json(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Attachments as stored: objects, or bare names in rows from before sizes
/// and types were kept.
fn attachments_from_json(text: &str) -> Vec<Attachment> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Name(String),
        Full(Attachment),
    }
    let stored: Vec<Stored> = serde_json::from_str(text).unwrap_or_default();
    stored
        .into_iter()
        .map(|s| match s {
            Stored::Name(name) => Attachment {
                name,
                ..Default::default()
            },
            Stored::Full(a) => a,
        })
        .collect()
}

fn category_str(c: Category) -> &'static str {
    match c {
        Category::People => "people",
        Category::Notifications => "notifications",
        Category::Newsletters => "newsletters",
    }
}

fn parse_category(s: &str) -> Category {
    match s {
        "notifications" => Category::Notifications,
        "newsletters" => Category::Newsletters,
        _ => Category::People,
    }
}

fn state_str(s: MessageState) -> &'static str {
    match s {
        MessageState::Inbox => "inbox",
        MessageState::Done => "done",
        MessageState::Snoozed => "snoozed",
        MessageState::Aside => "aside",
        MessageState::Deleted => "deleted",
        MessageState::Blocked => "blocked",
        MessageState::Filed => "filed",
    }
}

fn parse_state(s: &str) -> MessageState {
    match s {
        "done" => MessageState::Done,
        "snoozed" => MessageState::Snoozed,
        "aside" => MessageState::Aside,
        "deleted" => MessageState::Deleted,
        "blocked" => MessageState::Blocked,
        "filed" => MessageState::Filed,
        _ => MessageState::Inbox,
    }
}

fn place_str(p: Place) -> &'static str {
    match p {
        Place::Inbox => "inbox",
        Place::Archive => "archive",
        Place::Trash => "trash",
        Place::Blocked => "blocked",
        Place::Folder => "folder",
    }
}

fn parse_place(s: &str) -> Place {
    match s {
        "archive" => Place::Archive,
        "trash" => Place::Trash,
        "blocked" => Place::Blocked,
        "folder" => Place::Folder,
        _ => Place::Inbox,
    }
}

#[cfg(test)]
mod tests;
