//! The mail a phone shows: the Smart Inbox, laid out as the desktop app does
//! (apps/desktop/src/lib/layout.ts and conversation.ts), the other lists,
//! searches, one conversation, and what the user does with it.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use spark_store::{
    Category, Folder, FolderRole, GatekeeperMode, MailList, Message, MessageState, Patch, Query,
    Result, Store, domain_of, is_public_domain,
};

use crate::reminders::Reminded;

/// The Inbox's cards, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Card {
    /// Mail that reminders brought back.
    Reminders,
    Priority,
    /// Mail from senders the Gatekeeper asks about first.
    NewSenders,
    Pinned,
    Invitations,
    People,
    Responses,
    Notifications,
    Newsletters,
    Seen,
}

const CARDS: [Card; 10] = [
    Card::Reminders,
    Card::Priority,
    Card::NewSenders,
    Card::Pinned,
    Card::Invitations,
    Card::People,
    Card::Responses,
    Card::Notifications,
    Card::Newsletters,
    Card::Seen,
];

#[derive(Debug, Serialize)]
pub struct CardView {
    pub card: Card,
    /// How many conversations it has; `rows` may be fewer.
    pub total: usize,
    /// How many of them are unread.
    pub unread: usize,
    pub rows: Vec<Row>,
}

/// A conversation in a list, by its first email there.
#[derive(Debug, Serialize)]
pub struct Row {
    pub id: i64,
    pub account: i64,
    /// Who wrote in it.
    pub from: String,
    /// Who `id` is from.
    pub sender: String,
    pub address: String,
    /// Who it's to, in Sent and Drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub subject: String,
    pub snippet: String,
    /// When it came in, or came back from Snooze or for a reminder (Unix ms).
    pub at: i64,
    /// While it's snoozed, when it comes back, or `None` in it for someday.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reminder: Option<Reminded>,
    /// The code it carries for signing in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub unread: bool,
    pub pinned: bool,
    pub muted: bool,
    /// In New Senders, its sender waits to be accepted or blocked.
    pub waiting: bool,
    pub files: bool,
    /// How many emails it has.
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct Conversation {
    pub account: i64,
    pub subject: String,
    pub pinned: bool,
    pub muted: bool,
    /// Where the email it was opened with is kept, or the Inbox if a reminder
    /// brought it back there.
    pub state: MessageState,
    pub reminder: Option<Reminded>,
    /// Oldest first.
    pub emails: Vec<Email>,
    /// Answers still being written, such as the desktop app's Auto-Drafts.
    pub drafts: Vec<Unsent>,
}

/// A draft in a conversation.
#[derive(Debug, Serialize)]
pub struct Unsent {
    pub id: i64,
    pub snippet: String,
}

#[derive(Debug, Serialize)]
pub struct Email {
    pub id: i64,
    pub from: String,
    pub address: String,
    pub at: i64,
    pub snippet: String,
    pub unread: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The user wrote it.
    pub own: bool,
    /// Its sender waits to be accepted or blocked.
    pub waiting: bool,
    pub blocked: bool,
    /// The sender's domain, if it can be accepted or blocked as a whole.
    pub domain: Option<String>,
    /// It's from a mailing list that can be left.
    pub unsubscribe: bool,
}

/// What the user can do with a conversation.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Done,
    Delete,
    /// Back to the Inbox.
    Inbox,
    Aside,
    /// Until then (Unix ms), or someday.
    Snooze(Option<i64>),
    /// To a folder of its account.
    Move(i64),
    Read,
    Unread,
    Pin,
    Unpin,
    Mute,
    Unmute,
}

/// How something was before a change, for `put_back`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Was {
    Email(EmailWas),
    /// A reminder that had come due, at `at`.
    Due {
        reminder: i64,
        at: i64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailWas {
    id: i64,
    state: MessageState,
    folder: Option<i64>,
    snoozed_until: Option<i64>,
    aside_at: Option<i64>,
    unread: bool,
    pinned: bool,
}

/// A list beside the Inbox, by its name in the app's addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Pinned,
    Snoozed,
    Aside,
    Drafts,
    Sent,
    Done,
    Spam,
    Trash,
    /// Mail from senders the user blocked.
    Blocked,
    /// A server folder, by its stored id.
    Folder(i64),
}

impl FromStr for List {
    type Err = ();

    fn from_str(name: &str) -> std::result::Result<Self, ()> {
        Ok(match name {
            "pinned" => Self::Pinned,
            "snoozed" => Self::Snoozed,
            "aside" => Self::Aside,
            "drafts" => Self::Drafts,
            "sent" => Self::Sent,
            "done" => Self::Done,
            "spam" => Self::Spam,
            "trash" => Self::Trash,
            "blocked" => Self::Blocked,
            _ => Self::Folder(
                name.strip_prefix("folder-")
                    .and_then(|id| id.parse().ok())
                    .ok_or(())?,
            ),
        })
    }
}

impl List {
    fn stored(self) -> MailList {
        match self {
            Self::Pinned => MailList::Pinned,
            Self::Snoozed => MailList::State(MessageState::Snoozed),
            Self::Aside => MailList::State(MessageState::Aside),
            Self::Done => MailList::State(MessageState::Done),
            Self::Trash => MailList::State(MessageState::Deleted),
            Self::Blocked => MailList::State(MessageState::Blocked),
            Self::Drafts => MailList::Role(FolderRole::Drafts),
            Self::Sent => MailList::Role(FolderRole::Sent),
            Self::Spam => MailList::Role(FolderRole::Spam),
            Self::Folder(id) => MailList::Folder(id),
        }
    }

    /// The server folders its mail comes from.
    pub fn folders(self, store: &Store) -> Result<Vec<Folder>> {
        let role = match self {
            Self::Pinned | Self::Snoozed | Self::Aside => return Ok(Vec::new()),
            Self::Folder(id) => return Ok(store.folder(id)?.into_iter().collect()),
            Self::Drafts => FolderRole::Drafts,
            Self::Sent => FolderRole::Sent,
            Self::Done => FolderRole::Archive,
            Self::Spam => FolderRole::Spam,
            Self::Trash => FolderRole::Trash,
            Self::Blocked => FolderRole::Blocked,
        };
        let mut folders = store.folders()?;
        folders.retain(|f| f.role == Some(role));
        Ok(folders)
    }
}

/// What a conversation is known by: conversations of two accounts are apart.
type Key = (i64, i64);

fn key(m: &Message) -> Key {
    (m.account_id, m.conversation)
}

fn gone(m: &Message) -> bool {
    matches!(m.state, MessageState::Deleted | MessageState::Blocked)
}

/// When it shows as, in the Inbox.
fn inbox_time(m: &Message) -> i64 {
    let back = m.returned_at.max(m.reminder.map(|r| r.at));
    m.date.max(back.unwrap_or(0))
}

/// What it takes to put mail in words: which emails are drafts still being
/// written, which are the user's own, and what has a reminder.
struct Words {
    /// The Drafts folders.
    drafts: HashSet<i64>,
    /// Drafts that may not be in one yet.
    waiting: HashSet<i64>,
    own: HashSet<String>,
    reminders: HashMap<Key, Reminded>,
}

impl Words {
    fn new(store: &Store) -> Result<Self> {
        let folders = store.folders()?.into_iter();
        let accounts = store.accounts()?;
        let mut reminders = HashMap::new();
        for r in store.reminders()? {
            let about = r.message.map(|id| store.message(id)).transpose()?;
            if let Some(m) = about.flatten() {
                // The soonest comes first.
                reminders.entry(key(&m)).or_insert(Reminded::from(&r));
            }
        }
        Ok(Self {
            reminders,
            drafts: folders
                .filter(|f| f.role == Some(FolderRole::Drafts))
                .map(|f| f.id)
                .collect(),
            waiting: store.waiting_drafts()?,
            own: accounts.iter().map(|a| a.email.to_lowercase()).collect(),
        })
    }

    fn is_draft(&self, m: &Message) -> bool {
        self.waiting.contains(&m.id) || m.folders.iter().any(|id| self.drafts.contains(id))
    }

    /// Who wrote in a conversation, in order of their first email: one's
    /// whole name, or first names together ("Sam, Hannah, me").
    fn names(&self, conversation: &[&Message]) -> String {
        let mut seen = HashSet::new();
        let all: Vec<&str> = conversation
            .iter()
            .map(|m| (m, m.from_address.to_lowercase()))
            .filter(|(_, address)| seen.insert(address.clone()))
            .map(|(m, address)| {
                if self.own.contains(&address) {
                    "me"
                } else {
                    name(m)
                }
            })
            .collect();
        first_names(&all)
    }

    /// `m`'s conversation as a list's row.
    fn row(&self, m: &Message, conversation: &[&Message]) -> Row {
        let any = |test: fn(&Message) -> bool| conversation.iter().any(|m| test(m));
        Row {
            id: m.id,
            account: m.account_id,
            from: self.names(conversation),
            sender: name(m).to_owned(),
            address: m.from_address.to_lowercase(),
            to: None,
            subject: m.subject.clone(),
            snippet: m.snippet.clone(),
            at: inbox_time(m),
            until: (m.state == MessageState::Snoozed).then_some(m.snoozed_until),
            reminder: self.reminders.get(&key(m)).copied(),
            code: m.sign_in_code.clone(),
            unread: any(|m| m.unread),
            pinned: any(|m| m.pinned),
            muted: m.muted,
            waiting: false,
            files: any(|m| m.attachment.is_some()),
            count: conversation.len(),
        }
    }
}

fn name(m: &Message) -> &str {
    match m.from_name.trim() {
        "" => &m.from_address,
        name => name,
    }
}

/// One's whole name, or several first names.
fn first_names(all: &[&str]) -> String {
    if let [one] = all {
        return (*one).to_owned();
    }
    let short = |name: &&str| match name.split_whitespace().next() {
        Some(first) if !name.contains('@') => first.to_owned(),
        _ => (*name).to_owned(),
    };
    all.iter().map(short).collect::<Vec<_>>().join(", ")
}

/// Who an email is to, from entries like "Ana Ruiz <ana@example.com>".
pub fn recipients(to: &[String]) -> String {
    let name = |entry: &String| match entry.split_once('<') {
        Some((name, _)) if !name.trim().is_empty() => name.trim().trim_matches('"').to_owned(),
        _ => entry.trim().trim_matches(['<', '>']).to_owned(),
    };
    let names: Vec<String> = to.iter().map(name).collect();
    first_names(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The Inbox, or `account`'s part of it, with up to `shown` rows to a card.
/// Empty cards are left out.
pub fn inbox(
    store: &Store,
    account: Option<i64>,
    shown: impl Fn(Card) -> usize,
) -> Result<Vec<CardView>> {
    let messages = store.inbox_conversations()?;
    let words = Words::new(store)?;
    let screens = store.gatekeeper_mode()? == GatekeeperMode::BeforeInbox;
    let mut conversations: HashMap<Key, Vec<&Message>> = HashMap::new();
    let wanted = |m: &&Message| {
        account.is_none_or(|id| m.account_id == id) && !gone(m) && !words.is_draft(m)
    };
    // They come newest first.
    for m in messages.iter().rev().filter(wanted) {
        conversations.entry(key(m)).or_default().push(m);
    }
    let mut mail: Vec<&Message> = conversations
        .values()
        .flatten()
        .copied()
        .filter(|m| m.state == MessageState::Inbox || m.reminder.is_some())
        .collect();
    mail.sort_by_key(|m| (std::cmp::Reverse(inbox_time(m)), m.id));

    let mut cards: HashMap<Card, CardView> = HashMap::new();
    let mut listed = HashSet::new();
    for m in mail {
        let waits = m.screening && screens && m.state == MessageState::Inbox;
        if !listed.insert((key(m), waits)) {
            continue;
        }
        let conversation = &conversations[&key(m)];
        let any = |test: fn(&Message) -> bool| conversation.iter().any(|m| test(m));
        let unread = any(|m| m.unread);
        let card = if waits {
            Card::NewSenders
        } else if any(|m| m.reminder.is_some()) {
            // Read as a rule, it would be last of all in Seen.
            Card::Reminders
        } else if any(|m| m.priority) {
            Card::Priority
        } else if any(|m| m.pinned) {
            Card::Pinned
        } else if !unread {
            Card::Seen
        } else {
            match (m.invite_kind.as_deref(), m.category) {
                (Some("invitation"), _) => Card::Invitations,
                (Some("reply"), _) => Card::Responses,
                (_, Category::People) => Card::People,
                (_, Category::Notifications) => Card::Notifications,
                (_, Category::Newsletters) => Card::Newsletters,
            }
        };
        let view = cards.entry(card).or_insert_with(|| CardView {
            card,
            total: 0,
            unread: 0,
            rows: Vec::new(),
        });
        view.total += 1;
        view.unread += usize::from(unread);
        if view.rows.len() < shown(card) {
            view.rows.push(Row {
                waiting: waits,
                ..words.row(m, conversation)
            });
        }
    }
    Ok(CARDS.iter().filter_map(|c| cards.remove(c)).collect())
}

/// What the number on the app's icon counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Badge {
    /// Unread mail, but for notifications and newsletters.
    #[default]
    People,
    All,
    Off,
}

pub fn badge(cards: &[CardView], counts: Badge) -> usize {
    let counted = |card| match counts {
        Badge::People => !matches!(
            card,
            Card::NewSenders | Card::Notifications | Card::Newsletters
        ),
        Badge::All => true,
        Badge::Off => false,
    };
    let counted = cards.iter().filter(|view| counted(view.card));
    counted.map(|view| view.unread).sum()
}

/// The first `limit` conversations of `list`, and whether there are more.
pub fn list(
    store: &Store,
    list: List,
    account: Option<i64>,
    limit: usize,
) -> Result<(Vec<Row>, bool)> {
    let words = Words::new(store)?;
    let mut listed = store.listed(list.stored(), account, limit + 1)?;
    let more = listed.len() > limit;
    listed.truncate(limit);
    let rows = listed.iter().map(|m| {
        let conversation = with(&words, m, store.conversation(m.id)?);
        let mut row = words.row(m, &conversation.iter().collect::<Vec<_>>());
        if matches!(list, List::Sent | List::Drafts) {
            row.to = Some(recipients(&m.to));
        }
        if list == List::Drafts {
            row.count = 1;
        }
        Ok(row)
    });
    Ok((rows.collect::<Result<_>>()?, more))
}

/// The newest `limit` conversations with mail that `query` finds, and
/// whether there are more.
pub fn search(
    store: &Store,
    query: &str,
    account: Option<i64>,
    limit: usize,
) -> Result<(Vec<Row>, bool)> {
    let query = Query::parse(query);
    let words = Words::new(store)?;
    let filters = query.from.is_some() || query.has_attachment || query.unread_only;
    let found = if !query.terms().is_empty() {
        store.search(&query.text)?
    } else if filters {
        store.messages()?
    } else {
        Vec::new()
    };
    let mut listed = HashSet::new();
    let mut rows = Vec::new();
    for m in &found {
        let wanted = account.is_none_or(|id| m.account_id == id)
            && !gone(m)
            && query.matches(m)
            && !words.is_draft(m);
        if !wanted || !listed.insert(key(m)) {
            continue;
        }
        if rows.len() == limit {
            return Ok((rows, true));
        }
        let conversation = with(&words, m, store.conversation(m.id)?);
        rows.push(words.row(m, &conversation.iter().collect::<Vec<_>>()));
    }
    Ok((rows, false))
}

/// Of `opened`'s conversation, the emails shown with it: deleted and
/// blocked ones only with others like them.
fn with(words: &Words, opened: &Message, mut all: Vec<Message>) -> Vec<Message> {
    all.retain(|m| {
        m.id == opened.id || (!words.is_draft(m) && (!gone(m) || m.state == opened.state))
    });
    all
}

/// Email `id` and those shown with it, oldest first.
fn shown_with(store: &Store, words: &Words, id: i64) -> Result<Option<(Message, Vec<Message>)>> {
    let all = store.conversation(id)?;
    let Some(opened) = all.iter().find(|m| m.id == id).cloned() else {
        return Ok(None);
    };
    let all = with(words, &opened, all);
    Ok(Some((opened, all)))
}

/// Of emails `ids`, those still in the Inbox: their conversations' rows, and
/// whether the user has answered since.
pub fn in_inbox(store: &Store, ids: &[i64]) -> Result<HashMap<i64, (Row, bool)>> {
    let words = Words::new(store)?;
    let mut here = HashMap::new();
    for &id in ids {
        let Some((m, all)) = shown_with(store, &words, id)? else {
            continue;
        };
        if m.state != MessageState::Inbox {
            continue;
        }
        let answers = |e: &Message| {
            e.date > m.date && !gone(e) && words.own.contains(&e.from_address.to_lowercase())
        };
        let answered = all.iter().any(answers);
        let row = words.row(&m, &all.iter().collect::<Vec<_>>());
        here.insert(id, (row, answered));
    }
    Ok(here)
}

/// The unread emails in the Inbox of `id`'s conversation, oldest first.
pub fn unread_with(store: &Store, id: i64) -> Result<Vec<Message>> {
    let words = Words::new(store)?;
    let screens = store.gatekeeper_mode()? == GatekeeperMode::BeforeInbox;
    let mut all = store.conversation(id)?;
    all.retain(|m| {
        let waits = m.screening && screens;
        m.unread && m.state == MessageState::Inbox && !waits && !words.is_draft(m)
    });
    Ok(all)
}

/// The conversation of email `id`; `None` if that's gone.
pub fn conversation(store: &Store, id: i64) -> Result<Option<Conversation>> {
    let words = Words::new(store)?;
    let Some((opened, all)) = shown_with(store, &words, id)? else {
        return Ok(None);
    };
    let mut drafts = Vec::new();
    for m in store.conversation(id)? {
        // One held by a send is on its way out.
        if words.is_draft(&m) && !gone(&m) && !store.draft_held(m.id)? {
            drafts.push(Unsent {
                id: m.id,
                snippet: m.snippet,
            });
        }
    }
    let reminder = words.reminders.get(&key(&opened)).copied();
    Ok(Some(Conversation {
        account: opened.account_id,
        pinned: all.iter().any(|m| m.pinned),
        muted: opened.muted,
        state: match reminder {
            Some(r) if r.due && !gone(&opened) => MessageState::Inbox,
            _ => opened.state,
        },
        reminder,
        subject: opened.subject,
        drafts,
        emails: all
            .iter()
            .map(|m| Email {
                id: m.id,
                from: name(m).to_owned(),
                address: m.from_address.clone(),
                at: m.date,
                snippet: m.snippet.clone(),
                unread: m.unread,
                code: m.sign_in_code.clone(),
                own: words.own.contains(&m.from_address.to_lowercase()),
                waiting: m.screening && m.state == MessageState::Inbox,
                blocked: m.state == MessageState::Blocked,
                domain: domain_of(&m.from_address).filter(|d| !is_public_domain(d)),
                // Mail whose header wasn't read for it goes by its category.
                unsubscribe: m.unsubscribe.unwrap_or(m.category == Category::Newsletters),
            })
            .collect(),
    }))
}

/// Changes the conversations of `ids`, as the desktop app would. Returns the
/// accounts with something to tell their mail servers, and how what changed
/// was.
pub fn change(
    store: &mut Store,
    ids: &[i64],
    change: Change,
    now: i64,
) -> Result<(HashSet<i64>, Vec<Was>)> {
    let words = Words::new(store)?;
    let to = |state| Patch {
        state: Some(state),
        ..Default::default()
    };
    let patch = match change {
        Change::Done => to(MessageState::Done),
        Change::Delete => to(MessageState::Deleted),
        Change::Inbox => Patch {
            // At the top, as mail back from Snooze is.
            returned_at: Some(now),
            ..to(MessageState::Inbox)
        },
        Change::Aside => to(MessageState::Aside),
        Change::Snooze(until) => Patch {
            snoozed_until: until,
            ..to(MessageState::Snoozed)
        },
        Change::Move(folder) => Patch {
            folder: Some(folder),
            ..Default::default()
        },
        Change::Read | Change::Unread => Patch {
            unread: Some(matches!(change, Change::Unread)),
            ..Default::default()
        },
        Change::Pin | Change::Unpin => Patch {
            pinned: Some(matches!(change, Change::Pin)),
            ..Default::default()
        },
        Change::Mute | Change::Unmute => Patch::default(),
    };
    let mut was = Vec::new();
    let mut accounts = HashSet::new();
    let mut seen = HashSet::new();
    for &id in ids {
        let Some((opened, all)) = shown_with(store, &words, id)? else {
            continue;
        };
        // What a reminder brought back is dealt with, wherever it goes. Of
        // its emails only those in the Inbox go there, or about to be: the
        // one it's about may be in Sent, and stays.
        let due: Vec<_> = match change {
            Change::Read | Change::Unread | Change::Pin | Change::Unpin => Vec::new(),
            Change::Mute | Change::Unmute => Vec::new(),
            _ => all.iter().filter_map(|m| m.reminder).collect(),
        };
        let here = |m: &Message| match m.state {
            MessageState::Inbox => !m.screening,
            MessageState::Aside | MessageState::Snoozed => true,
            _ => false,
        };
        let reminded = !due.is_empty() && all.iter().any(here);
        let only_reminded = !due.is_empty() && !reminded;
        for r in due {
            was.push(Was::Due {
                reminder: r.id,
                at: r.at,
            });
            match change {
                Change::Snooze(Some(until)) if only_reminded => {
                    store.set_reminder(r.id, Some(until))?
                }
                _ => store.finish_reminder(r.id, true)?,
            }
        }
        if only_reminded && matches!(change, Change::Done | Change::Snooze(Some(_))) {
            continue;
        }
        let changes = |m: &Message| match change {
            Change::Read => m.unread,
            Change::Unpin => m.pinned,
            Change::Unread | Change::Pin => m.id == id,
            Change::Mute | Change::Unmute => false,
            _ if reminded => here(m),
            // Your own replies stay in Sent while the rest leaves the Inbox.
            _ => {
                (m.state, m.folder, m.screening) == (opened.state, opened.folder, opened.screening)
            }
        };
        if matches!(change, Change::Mute | Change::Unmute) {
            store.set_muted(opened.conversation, matches!(change, Change::Mute))?;
        }
        for m in all.iter().filter(|m| changes(m)) {
            if !seen.insert(m.id) {
                continue;
            }
            accounts.insert(m.account_id);
            was.push(Was::Email(EmailWas {
                id: m.id,
                state: m.state,
                folder: m.folder,
                snoozed_until: m.snoozed_until,
                aside_at: m.aside_at,
                unread: m.unread,
                pinned: m.pinned,
            }));
        }
    }
    let changes: Vec<_> = emails(&was).map(|w| (w.id, patch.clone())).collect();
    store.update_all(&changes, now)?;
    Ok((accounts, was))
}

fn emails(was: &[Was]) -> impl Iterator<Item = &EmailWas> {
    was.iter().filter_map(|w| match w {
        Was::Email(email) => Some(email),
        Was::Due { .. } => None,
    })
}

/// Undoes a change: everything is again how it `was`. Returns the emails'
/// accounts.
pub fn put_back(store: &mut Store, was: &[Was], now: i64) -> Result<HashSet<i64>> {
    let changes: Vec<_> = emails(was)
        .map(|w| {
            let filed = w.state == MessageState::Filed;
            let patch = Patch {
                state: Some(w.state),
                folder: w.folder.filter(|_| filed),
                snoozed_until: w.snoozed_until,
                aside_at: w.aside_at,
                unread: Some(w.unread),
                pinned: Some(w.pinned),
                ..Default::default()
            };
            (w.id, patch)
        })
        .collect();
    store.update_all(&changes, now)?;
    for w in was {
        // After the emails: moving one ends its reminder.
        if let Was::Due { reminder, at } = w {
            store.reopen_reminder(*reminder, *at)?;
        }
    }
    let mut accounts = HashSet::new();
    for w in emails(was) {
        accounts.extend(store.message(w.id)?.map(|m| m.account_id));
    }
    Ok(accounts)
}

#[cfg(test)]
mod tests {
    use spark_store::{AccountKind, Added, Incoming, NewAccount};

    use super::*;

    fn store() -> (Store, i64) {
        let store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@example.com",
                name: "Me",
                label: "Me",
                config: "{}",
            })
            .unwrap();
        (store, account.id)
    }

    /// An email that arrives at `date`, in reply to the one at `to`.
    fn arrives(store: &mut Store, account: i64, date: i64, from: &str, to: Option<i64>) -> i64 {
        let added = store
            .add_incoming(
                &Incoming {
                    account_id: account,
                    mailbox: Some("INBOX".into()),
                    uid: Some(date as u32),
                    message_id: Some(format!("<{date}@x>")),
                    in_reply_to: to.map(|to| format!("<{to}@x>")),
                    from_name: from.into(),
                    from_address: format!("{}@example.com", from.to_lowercase()),
                    subject: "Lunch".into(),
                    date,
                    unread: true,
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let Added::New(id) = added else {
            panic!("it's new");
        };
        id
    }

    fn cards(store: &Store) -> Vec<(Card, Vec<i64>)> {
        let inbox = inbox(store, None, |_| 50).unwrap();
        let ids = |view: &CardView| view.rows.iter().map(|r| r.id).collect();
        inbox.iter().map(|view| (view.card, ids(view))).collect()
    }

    #[test]
    fn the_inbox_has_a_row_for_each_conversation() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let ben = arrives(&mut store, account, 2, "Ben", None);
        let reply = arrives(&mut store, account, 3, "Cy", Some(1));
        assert_eq!(cards(&store), [(Card::People, vec![reply, ben])]);
        let row = &inbox(&store, None, |_| 1).unwrap()[0];
        assert_eq!((row.total, row.rows.len()), (2, 1));
        assert_eq!(
            (row.rows[0].from.as_str(), row.rows[0].count),
            ("Ana, Cy", 2)
        );

        // Read ones go to Seen; an unread email anywhere in it keeps it up.
        change(&mut store, &[ben], Change::Read, 10).unwrap();
        assert_eq!(
            cards(&store),
            [(Card::People, vec![reply]), (Card::Seen, vec![ben])]
        );
        change(&mut store, &[ben], Change::Pin, 10).unwrap();
        assert_eq!(cards(&store)[0], (Card::Pinned, vec![ben]));

        let opened = conversation(&store, reply).unwrap().unwrap();
        let emails: Vec<i64> = opened.emails.iter().map(|e| e.id).collect();
        assert_eq!(opened.state, MessageState::Inbox);
        assert_eq!(emails, [ana, reply]);
        assert!(conversation(&store, 999).unwrap().is_none());
    }

    #[test]
    fn done_takes_the_conversation_out_until_its_undone() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let reply = arrives(&mut store, account, 2, "Ben", Some(1));
        let (of, was) = change(&mut store, &[reply, 999], Change::Done, 10).unwrap();
        let ids: Vec<i64> = emails(&was).map(|w| w.id).collect();
        assert_eq!((of, ids), (HashSet::from([account]), vec![ana, reply]));
        assert!(cards(&store).is_empty());
        assert_eq!(store.pending(account, 100, 0).unwrap().len(), 2);
        let (done, more) = list(&store, List::Done, None, 5).unwrap();
        assert_eq!((done[0].id, done.len(), more), (reply, 1, false));

        let accounts = put_back(&mut store, &was, 11).unwrap();
        assert_eq!(accounts, HashSet::from([account]));
        assert_eq!(cards(&store), [(Card::People, vec![reply])]);
        // The mail server never hears of it.
        assert!(store.pending(account, 100, 0).unwrap().is_empty());
        let (accounts, was) = change(&mut store, &[999], Change::Done, 10).unwrap();
        assert!(accounts.is_empty() && was.is_empty());
    }

    #[test]
    fn snoozed_mail_waits_in_its_list() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let ben = arrives(&mut store, account, 2, "Ben", None);
        let later = Change::Snooze(Some(5_000));
        let (_, was) = change(&mut store, &[ana], later, 10).unwrap();
        assert_eq!(cards(&store), [(Card::People, vec![ben])]);
        let (snoozed, _) = list(&store, List::Snoozed, None, 5).unwrap();
        assert_eq!((snoozed[0].id, snoozed[0].until), (ana, Some(Some(5_000))));
        // It's this server's own: the mail server isn't told.
        assert!(store.pending(account, 100, 0).unwrap().is_empty());

        put_back(&mut store, &was, 11).unwrap();
        assert_eq!(cards(&store), [(Card::People, vec![ben, ana])]);
        change(&mut store, &[ana], Change::Snooze(None), 12).unwrap();
        // Back by hand, it's at the top.
        change(&mut store, &[ana], Change::Inbox, 13).unwrap();
        assert_eq!(cards(&store), [(Card::People, vec![ana, ben])]);
        assert!(list(&store, List::Snoozed, None, 5).unwrap().0.is_empty());
    }

    #[test]
    fn a_reminder_brings_mail_back_until_its_done() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let ben = arrives(&mut store, account, 2, "Ben", None);
        let sent = arrives(&mut store, account, 3, "Me", None);
        change(&mut store, &[ana, sent], Change::Done, 10).unwrap();
        change(&mut store, &[ana, ben, sent], Change::Read, 10).unwrap();
        for id in [ana, sent] {
            store.remind_about(id, 100, true, 10).unwrap();
        }
        let (rows, _) = list(&store, List::Done, None, 5).unwrap();
        let told = rows[0].reminder.unwrap();
        assert_eq!((told.at, told.due, told.on_received), (100, false, false));
        assert_eq!(cards(&store), [(Card::Seen, vec![ben])]);

        let synced = HashMap::from([(account, 100)]);
        assert_eq!(store.wake_reminders(100, &synced).unwrap().due.len(), 2);
        // First of all, though they were read.
        let back = |store: &Store| match &cards(store)[..] {
            [(Card::Reminders, ids), (Card::Seen, seen)] if *seen == [ben] => ids.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(back(&store), [ana, sent]);
        let opened = conversation(&store, sent).unwrap().unwrap();
        assert!(opened.reminder.unwrap().due);
        assert_eq!(opened.state, MessageState::Inbox);

        // Done ends it, and the email stays where it's kept.
        let (of, was) = change(&mut store, &[sent], Change::Done, 110).unwrap();
        assert!(of.is_empty() && matches!(was[..], [Was::Due { at: 100, .. }]));
        assert_eq!(back(&store), [ana]);
        put_back(&mut store, &was, 111).unwrap();
        assert_eq!(back(&store), [ana, sent]);

        // Snoozed, it comes again then; deleted, its email goes too.
        let (_, was) = change(&mut store, &[sent], Change::Snooze(Some(200)), 120).unwrap();
        assert_eq!(back(&store), [ana]);
        assert_eq!(store.reminders().unwrap()[1].remind_at, 200);
        put_back(&mut store, &was, 121).unwrap();
        let (_, was) = change(&mut store, &[ana, sent], Change::Delete, 130).unwrap();
        assert_eq!(was.len(), 4);
        assert_eq!(cards(&store), [(Card::Seen, vec![ben])]);
        put_back(&mut store, &was, 131).unwrap();
        assert_eq!(back(&store), [ana, sent]);

        // With an answer in the Inbox, that's what goes.
        let answer = arrives(&mut store, account, 140, "Cy", Some(1));
        let (_, was) = change(&mut store, &[answer], Change::Done, 150).unwrap();
        let ids: Vec<i64> = emails(&was).map(|w| w.id).collect();
        assert_eq!((ids, was.len()), (vec![answer], 2));
        assert_eq!(back(&store), [sent]);
    }

    #[test]
    fn mail_moves_to_a_folder_and_back() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let shop = spark_store::RemoteFolder {
            remote_id: "Shop".into(),
            parent: None,
            name: "Shop".into(),
            role: None,
            selectable: true,
        };
        store.replace_folders(account, &[shop]).unwrap();
        let shop = store.folders().unwrap()[0].id;
        assert_eq!(format!("folder-{shop}").parse(), Ok(List::Folder(shop)));
        let in_shop = |store: &Store| list(store, List::Folder(shop), None, 5).unwrap().0.len();
        let (_, was) = change(&mut store, &[ana], Change::Move(shop), 10).unwrap();
        assert_eq!((cards(&store).len(), in_shop(&store)), (0, 1));
        put_back(&mut store, &was, 11).unwrap();
        assert_eq!((cards(&store).len(), in_shop(&store)), (1, 0));
        assert!(change(&mut store, &[ana], Change::Move(999), 10).is_err());
    }

    #[test]
    fn a_search_finds_conversations() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let reply = arrives(&mut store, account, 2, "Ben", Some(1));
        let cy = arrives(&mut store, account, 3, "Cy", None);
        let ids = |store: &Store, query, limit| -> (Vec<i64>, bool) {
            let (rows, more) = search(store, query, None, limit).unwrap();
            (rows.iter().map(|r| r.id).collect(), more)
        };
        assert_eq!(ids(&store, "lun", 9), (vec![cy, reply], false));
        assert_eq!(ids(&store, "lun", 1), (vec![cy], true));
        assert_eq!(ids(&store, "from:ana", 9), (vec![ana], false));
        assert_eq!(ids(&store, " ", 9), (vec![], false));
        change(&mut store, &[cy], Change::Delete, 10).unwrap();
        assert_eq!(ids(&store, "lunch", 9), (vec![reply], false));
    }

    #[test]
    fn the_badge_counts_unread_mail_from_people() {
        let (mut store, account) = store();
        arrives(&mut store, account, 1, "Ana", None);
        let ben = arrives(&mut store, account, 2, "Ben", None);
        change(&mut store, &[ben], Change::Read, 10).unwrap();
        let cards = inbox(&store, None, |_| 1).unwrap();
        assert_eq!(badge(&cards, Badge::People), 1);
        assert_eq!(badge(&cards, Badge::All), 1);
        assert_eq!(badge(&cards, Badge::Off), 0);
    }

    #[test]
    fn recipients_go_by_name() {
        let to = |to: &[&str]| recipients(&to.iter().map(|&to| to.into()).collect::<Vec<_>>());
        assert_eq!(to(&["Ana Ruiz <ana@example.com>"]), "Ana Ruiz");
        assert_eq!(
            to(&["Ana Ruiz <a@example.com>", "b@example.com"]),
            "Ana, b@example.com"
        );
    }
}
