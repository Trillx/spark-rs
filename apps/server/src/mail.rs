//! The mail a phone shows: the Smart Inbox, laid out as the desktop app does
//! (apps/desktop/src/lib/layout.ts and conversation.ts), one conversation,
//! and what the user does with it. Reminders stay on the computer they're
//! set on, so mail that's only in its Inbox for one isn't here.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use spark_store::{
    Category, FolderRole, GatekeeperMode, Message, MessageState, Patch, Result, Store,
};

/// The Inbox's cards, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Card {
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

const CARDS: [Card; 9] = [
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
    pub rows: Vec<Row>,
}

/// A conversation in the Inbox, by its newest email there.
#[derive(Debug, Serialize)]
pub struct Row {
    pub id: i64,
    pub account: i64,
    /// Who wrote in it.
    pub from: String,
    pub subject: String,
    pub snippet: String,
    /// When it came in, or came back from Snooze (Unix ms).
    pub at: i64,
    pub unread: bool,
    pub pinned: bool,
    pub files: bool,
    /// How many emails it has.
    pub count: usize,
}

#[derive(Debug, Serialize)]
pub struct Conversation {
    pub subject: String,
    pub pinned: bool,
    /// It's in the Inbox, for Done and Delete to take it out.
    pub inbox: bool,
    /// Oldest first.
    pub emails: Vec<Email>,
}

#[derive(Debug, Serialize)]
pub struct Email {
    pub id: i64,
    pub from: String,
    pub address: String,
    pub at: i64,
    pub snippet: String,
    pub unread: bool,
}

/// What the user can do with a conversation.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Done,
    Delete,
    Read,
    Unread,
    Pin,
    Unpin,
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
    m.date.max(m.returned_at.unwrap_or(0))
}

/// Whether an email is a draft still being written.
fn drafts(store: &Store) -> Result<impl Fn(&Message) -> bool + use<>> {
    let folders: HashSet<i64> = store
        .folders()?
        .into_iter()
        .filter(|f| f.role == Some(FolderRole::Drafts))
        .map(|f| f.id)
        .collect();
    Ok(move |m: &Message| m.folders.iter().any(|id| folders.contains(id)))
}

/// The user's own addresses, in lowercase.
fn own_addresses(store: &Store) -> Result<HashSet<String>> {
    let accounts = store.accounts()?;
    Ok(accounts.iter().map(|a| a.email.to_lowercase()).collect())
}

fn is_own(m: &Message, own: &HashSet<String>) -> bool {
    own.contains(&m.from_address.to_lowercase())
}

fn name(m: &Message) -> &str {
    match m.from_name.trim() {
        "" => &m.from_address,
        name => name,
    }
}

/// Who wrote in a conversation, in order of their first email: one's whole
/// name, or first names together ("Sam, Hannah, me").
fn names(conversation: &[&Message], own: &HashSet<String>) -> String {
    let mut seen = HashSet::new();
    let all: Vec<&str> = conversation
        .iter()
        .filter(|m| seen.insert(m.from_address.to_lowercase()))
        .map(|m| if is_own(m, own) { "me" } else { name(m) })
        .collect();
    if let [one] = all[..] {
        return one.to_owned();
    }
    let short = |name: &str| match name.split_whitespace().next() {
        Some(first) if !name.contains('@') => first.to_owned(),
        _ => name.to_owned(),
    };
    all.into_iter().map(short).collect::<Vec<_>>().join(", ")
}

/// The Inbox, with up to `shown` rows to a card. Empty cards are left out.
pub fn inbox(store: &Store, shown: impl Fn(Card) -> usize) -> Result<Vec<CardView>> {
    let messages = store.inbox_conversations()?;
    let is_draft = drafts(store)?;
    let own = own_addresses(store)?;
    let screens = store.gatekeeper_mode()? == GatekeeperMode::BeforeInbox;
    let mut conversations: HashMap<Key, Vec<&Message>> = HashMap::new();
    // They come newest first.
    for m in messages.iter().rev().filter(|m| !gone(m) && !is_draft(m)) {
        conversations.entry(key(m)).or_default().push(m);
    }
    let mut mail: Vec<&Message> = conversations
        .values()
        .flatten()
        .copied()
        .filter(|m| m.state == MessageState::Inbox)
        .collect();
    mail.sort_by_key(|m| (std::cmp::Reverse(inbox_time(m)), m.id));

    let mut cards: HashMap<Card, CardView> = HashMap::new();
    let mut listed = HashSet::new();
    for m in mail {
        let waits = m.screening && screens;
        if !listed.insert((key(m), waits)) {
            continue;
        }
        let conversation = &conversations[&key(m)];
        let any = |test: fn(&Message) -> bool| conversation.iter().any(|m| test(m));
        let row = Row {
            id: m.id,
            account: m.account_id,
            from: String::new(),
            subject: m.subject.clone(),
            snippet: m.snippet.clone(),
            at: inbox_time(m),
            unread: any(|m| m.unread),
            pinned: any(|m| m.pinned),
            files: any(|m| m.attachment.is_some()),
            count: conversation.len(),
        };
        let card = if waits {
            Card::NewSenders
        } else if any(|m| m.priority) {
            Card::Priority
        } else if row.pinned {
            Card::Pinned
        } else if !row.unread {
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
            rows: Vec::new(),
        });
        view.total += 1;
        if view.rows.len() < shown(card) {
            view.rows.push(Row {
                from: names(conversation, &own),
                ..row
            });
        }
    }
    Ok(CARDS.iter().filter_map(|c| cards.remove(c)).collect())
}

/// The emails shown with `id`, oldest first: deleted and blocked ones only
/// with others like them.
fn shown_with(store: &Store, id: i64) -> Result<Option<(Message, Vec<Message>)>> {
    let is_draft = drafts(store)?;
    let mut all = store.conversation(id)?;
    let Some(opened) = all.iter().find(|m| m.id == id).cloned() else {
        return Ok(None);
    };
    all.retain(|m| m.id == id || (!is_draft(m) && (!gone(m) || m.state == opened.state)));
    Ok(Some((opened, all)))
}

/// The conversation of email `id`; `None` if that's gone.
pub fn conversation(store: &Store, id: i64) -> Result<Option<Conversation>> {
    let Some((opened, all)) = shown_with(store, id)? else {
        return Ok(None);
    };
    Ok(Some(Conversation {
        pinned: all.iter().any(|m| m.pinned),
        inbox: opened.state == MessageState::Inbox,
        subject: opened.subject,
        emails: all
            .iter()
            .map(|m| Email {
                id: m.id,
                from: name(m).to_owned(),
                address: m.from_address.clone(),
                at: m.date,
                snippet: m.snippet.clone(),
                unread: m.unread,
            })
            .collect(),
    }))
}

/// Changes the conversation of email `id`, as the desktop app would.
/// Returns its account and the emails that changed, for `put_back`; `None`
/// if it's gone.
pub fn change(
    store: &mut Store,
    id: i64,
    change: Change,
    now: i64,
) -> Result<Option<(i64, Vec<i64>)>> {
    let Some((opened, all)) = shown_with(store, id)? else {
        return Ok(None);
    };
    // Your own replies stay in Sent while the rest leaves the Inbox.
    let together = |m: &&Message| {
        (m.state, m.folder, m.screening) == (opened.state, opened.folder, opened.screening)
    };
    let ids = |test: &dyn Fn(&&Message) -> bool| -> Vec<i64> {
        all.iter().filter(test).map(|m| m.id).collect()
    };
    let to = |state| Patch {
        state: Some(state),
        ..Default::default()
    };
    let (ids, patch) = match change {
        Change::Done => (ids(&together), to(MessageState::Done)),
        Change::Delete => (ids(&together), to(MessageState::Deleted)),
        Change::Read | Change::Unread => {
            let unread = matches!(change, Change::Unread);
            let ids = if unread { vec![id] } else { ids(&|m| m.unread) };
            let patch = Patch {
                unread: Some(unread),
                ..Default::default()
            };
            (ids, patch)
        }
        Change::Pin | Change::Unpin => {
            let pinned = matches!(change, Change::Pin);
            let ids = if pinned { vec![id] } else { ids(&|m| m.pinned) };
            let patch = Patch {
                pinned: Some(pinned),
                ..Default::default()
            };
            (ids, patch)
        }
    };
    for &id in &ids {
        store.update(id, &patch, now)?;
    }
    Ok(Some((opened.account_id, ids)))
}

/// Undoes Done or Delete: emails `ids` go back to the Inbox. Returns their
/// accounts.
pub fn put_back(store: &mut Store, ids: &[i64], now: i64) -> Result<HashSet<i64>> {
    let patch = Patch {
        state: Some(MessageState::Inbox),
        ..Default::default()
    };
    let mut accounts = HashSet::new();
    for &id in ids {
        if let Some(m) = store.update(id, &patch, now)? {
            accounts.insert(m.account_id);
        }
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
        let inbox = inbox(store, |_| 50).unwrap();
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
        let row = &inbox(&store, |_| 1).unwrap()[0];
        assert_eq!((row.total, row.rows.len()), (2, 1));
        assert_eq!(
            (row.rows[0].from.as_str(), row.rows[0].count),
            ("Ana, Cy", 2)
        );

        // Read ones go to Seen; an unread email anywhere in it keeps it up.
        change(&mut store, ben, Change::Read, 10).unwrap().unwrap();
        assert_eq!(
            cards(&store),
            [(Card::People, vec![reply]), (Card::Seen, vec![ben])]
        );
        change(&mut store, ben, Change::Pin, 10).unwrap().unwrap();
        assert_eq!(cards(&store)[0], (Card::Pinned, vec![ben]));

        let opened = conversation(&store, reply).unwrap().unwrap();
        let emails: Vec<i64> = opened.emails.iter().map(|e| e.id).collect();
        assert!(opened.inbox);
        assert_eq!(emails, [ana, reply]);
        assert!(conversation(&store, 999).unwrap().is_none());
    }

    #[test]
    fn done_takes_the_conversation_out_until_its_undone() {
        let (mut store, account) = store();
        let ana = arrives(&mut store, account, 1, "Ana", None);
        let reply = arrives(&mut store, account, 2, "Ben", Some(1));
        let (of, ids) = change(&mut store, reply, Change::Done, 10)
            .unwrap()
            .unwrap();
        assert_eq!((of, ids.as_slice()), (account, &[ana, reply][..]));
        assert!(cards(&store).is_empty());
        assert_eq!(store.pending(account, 100, 0).unwrap().len(), 2);

        assert_eq!(
            put_back(&mut store, &ids, 11).unwrap(),
            HashSet::from([account])
        );
        assert_eq!(cards(&store), [(Card::People, vec![reply])]);
        // The mail server never hears of it.
        assert!(store.pending(account, 100, 0).unwrap().is_empty());
        assert!(change(&mut store, 999, Change::Done, 10).unwrap().is_none());
    }
}
