//! The demo mailbox shown until a real account is added.
//!
//! The messages come from `demo/mailbox.json`, which the browser preview
//! (`src/api.ts`) also reads. Each entry gives its age in minutes instead of a
//! date, so the demo always looks recent; loading turns that into a timestamp.
//! Changes live in memory only.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;
use spark_mail::draft::{Draft, Original, OutgoingAttachment};
use spark_mail::invite::{Answer, Card, Kind, Person};
use spark_mail::sending::{SendingMail, SentContent, snippet_of};
use spark_mail::{drafts, parse};
use spark_store::{
    AccountKind, AutoLabel, Category, Change, Contact, Decision, DraftOption, FolderRole,
    GatekeeperMode, Incoming, MessageState, NewAccount, Patch, PriorityUndo, Screen, SenderStatus,
    Store, domain_of, is_public_domain, now_ms, same_topic,
};

use crate::mailbox::{
    AccountView, FolderView, Message, SendingView, SignIn, SyncView, sending_view,
};

/// The demo's two accounts, "personal" and "work" in the JSON.
pub fn accounts() -> Vec<AccountView> {
    let account = |id, kind, email: &str, label: &str, color: &str, provider| AccountView {
        id,
        kind,
        email: email.into(),
        name: "Me".into(),
        label: label.into(),
        color: color.into(),
        provider,
        sign_in: SignIn::Password,
        demo: true,
        sync: SyncView::default(),
        has_older: false,
    };
    vec![
        account(
            1,
            AccountKind::Gmail,
            "me@gmail.com",
            "Personal",
            "#0ea5e9",
            "Gmail",
        ),
        account(
            2,
            AccountKind::Microsoft,
            "me@outlook.com",
            "Work",
            "#f59e0b",
            "Microsoft 365",
        ),
    ]
}

/// One entry of `demo/folders.json`.
#[derive(Deserialize)]
struct DemoFolder {
    id: i64,
    account: String,
    name: String,
    #[serde(default)]
    parent: Option<i64>,
    #[serde(default)]
    role: Option<FolderRole>,
    members: Vec<i64>,
}

fn demo_folders() -> Vec<DemoFolder> {
    serde_json::from_str(include_str!("../../demo/folders.json"))
        .expect("demo/folders.json is valid")
}

fn account_id(name: &str) -> i64 {
    if name == "work" { 2 } else { 1 }
}

/// The demo accounts' folders, as if synced.
pub fn folders() -> Vec<FolderView> {
    demo_folders()
        .into_iter()
        .map(|f| FolderView {
            id: f.id,
            account: account_id(&f.account),
            name: f.name,
            parent: f.parent,
            role: f.role,
            selectable: true,
            synced: true,
            has_older: false,
            label: None,
        })
        .collect()
}

/// One entry of `demo/mailbox.json`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoEntry {
    id: i64,
    account: String,
    category: Category,
    #[serde(default)]
    state: MessageState,
    #[serde(default)]
    unread: bool,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    priority: bool,
    #[serde(default)]
    screening: bool,
    from: String,
    address: String,
    /// Sent mail and drafts say who they're to.
    #[serde(default)]
    to: Vec<String>,
    age_minutes: i64,
    subject: String,
    snippet: String,
    body: Vec<String>,
    #[serde(default)]
    attachment: Option<String>,
    /// The message whose conversation it's part of.
    #[serde(default)]
    conversation: Option<i64>,
    /// The email's own HTML, for the few demo messages that have one.
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    invite: Option<DemoInvite>,
    /// The Auto-Label it shows, as if inbox automation had given it one.
    #[serde(default)]
    auto_label: Option<AutoLabel>,
    /// The draft replying to it, as if inbox automation had written one.
    #[serde(default)]
    auto_draft: Option<i64>,
    /// For such a draft, the replies it offers.
    #[serde(default)]
    auto_draft_options: Vec<DraftOption>,
    /// The sign-in code it carries, as sync would find it.
    #[serde(default)]
    sign_in_code: Option<String>,
}

/// The demo accounts and their mail in a store of their own, for recipient
/// suggestions.
fn people(messages: &[Message]) -> Store {
    let mut store = Store::open_in_memory().expect("an in-memory database opens");
    for a in accounts() {
        store
            .add_account(&NewAccount {
                kind: a.kind,
                email: &a.email,
                name: &a.name,
                label: &a.label,
                config: "{}",
            })
            .expect("a demo account is stored");
    }
    for m in messages {
        let incoming = Incoming {
            account_id: m.account,
            message_id: Some(format!("<demo-{}@spark-rs>", m.id)),
            from_name: m.from.clone(),
            from_address: m.address.clone(),
            reply_to: Some(m.reply_to.clone()),
            to: m.to.clone(),
            date: m.timestamp,
            ..Default::default()
        };
        store
            .add_incoming(&incoming, false)
            .expect("a demo message is stored");
    }
    store
}

/// A demo email's calendar invite, starting `start_minutes` from now.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DemoInvite {
    kind: Kind,
    summary: String,
    start_minutes: i64,
    minutes: i64,
    #[serde(default)]
    location: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    call_link: Option<String>,
    organizer: Person,
    attendees: Vec<Person>,
}

/// The messages, the drafts, the answers given to demo invitations, the
/// people in the demo mail, the Gatekeeper's decisions, and the Priority
/// senders (lowercased).
pub struct DemoMailbox(
    Mutex<Vec<Message>>,
    Mutex<DemoDrafts>,
    Mutex<HashMap<i64, Answer>>,
    Mutex<Store>,
    Mutex<DemoGatekeeper>,
    Mutex<BTreeSet<String>>,
    /// Senders' chosen categories, lowercased (Change category).
    Mutex<HashMap<String, Category>>,
);

/// Gatekeeper decisions, by lowercased address and domain, and the mode.
#[derive(Default)]
struct DemoGatekeeper {
    senders: HashMap<String, Decision>,
    domains: HashMap<String, Decision>,
    mode: GatekeeperMode,
}

impl DemoGatekeeper {
    fn status(&self, address: &str) -> SenderStatus {
        let domain = domain_of(address);
        SenderStatus {
            sender: self.senders.get(&address.to_lowercase()).copied(),
            domain: domain.as_ref().and_then(|d| self.domains.get(d).copied()),
            public_domain: domain.is_some_and(|d| is_public_domain(&d)),
        }
    }
}

/// Drafts saved in the demo as the composer had them, and drafts "sent", by
/// outbox id.
#[derive(Default)]
struct DemoDrafts {
    saved: HashMap<i64, Draft>,
    sending: BTreeMap<i64, DemoSend>,
}

/// A draft "sent" in the demo: until its undo window is over, as if it was
/// queued.
struct DemoSend {
    draft: Draft,
    /// The saved draft it came from, out of the list meanwhile.
    saved: Option<Message>,
    /// Its copy in Sent, once "delivered".
    stored: Option<i64>,
}

impl DemoMailbox {
    pub fn load() -> Self {
        let messages = demo_messages(now_ms());
        let people = people(&messages);
        // Senders not waiting in the Gatekeeper were accepted, as after a first sync.
        let mut gatekeeper = DemoGatekeeper::default();
        for m in messages.iter().filter(|m| !m.screening) {
            gatekeeper
                .senders
                .insert(m.address.to_lowercase(), Decision::Accepted);
        }
        Self(
            Mutex::new(messages),
            Mutex::new(DemoDrafts::default()),
            Mutex::default(),
            Mutex::new(people),
            Mutex::new(gatekeeper),
            Mutex::default(),
            Mutex::default(),
        )
    }

    pub fn priority_senders(&self) -> Vec<String> {
        self.5.lock().unwrap().iter().cloned().collect()
    }

    /// As `Store::prioritize_senders`.
    pub fn prioritize_senders(
        &self,
        addresses: &[String],
        priority: bool,
    ) -> Result<PriorityUndo, String> {
        let mut senders = self.5.lock().unwrap();
        let mut messages = self.0.lock().unwrap();
        let addresses: Vec<String> = addresses.iter().map(|a| a.trim().to_lowercase()).collect();
        // All or nothing, as the store's transaction is.
        for address in &addresses {
            if !address.contains('@') {
                return Err("That isn't an email address.".into());
            }
            if priority
                && accounts()
                    .iter()
                    .any(|a| a.email.eq_ignore_ascii_case(address))
            {
                return Err("That's one of your own addresses.".into());
            }
        }
        let mut undo = PriorityUndo {
            priority: !priority,
            ..Default::default()
        };
        for address in addresses {
            let changed = if priority {
                senders.insert(address.clone())
            } else {
                senders.remove(&address)
            };
            if changed {
                undo.senders.push(address.clone());
            }
            for m in messages
                .iter_mut()
                .filter(|m| m.priority != priority && m.address.eq_ignore_ascii_case(&address))
            {
                m.priority = priority;
                undo.messages.push(m.id);
            }
        }
        Ok(undo)
    }

    pub fn undo_prioritize(&self, undo: &PriorityUndo) {
        let mut senders = self.5.lock().unwrap();
        for address in &undo.senders {
            if undo.priority {
                senders.insert(address.to_lowercase());
            } else {
                senders.remove(&address.to_lowercase());
            }
        }
        for m in self
            .0
            .lock()
            .unwrap()
            .iter_mut()
            .filter(|m| undo.messages.contains(&m.id))
        {
            m.priority = undo.priority;
        }
    }

    pub fn gatekeeper_mode(&self) -> GatekeeperMode {
        self.4.lock().unwrap().mode
    }

    /// As `Store::set_gatekeeper_mode`.
    pub fn set_gatekeeper_mode(&self, mode: GatekeeperMode) {
        let mut gatekeeper = self.4.lock().unwrap();
        gatekeeper.mode = mode;
        if mode == GatekeeperMode::Off {
            for m in self.0.lock().unwrap().iter_mut().filter(|m| m.screening) {
                m.screening = false;
                gatekeeper
                    .senders
                    .insert(m.address.to_lowercase(), Decision::Accepted);
            }
        }
    }

    pub fn sender_status(&self, address: &str) -> SenderStatus {
        self.4.lock().unwrap().status(address)
    }

    /// As `Store::decide`, without the senders the store accepts by rule.
    pub fn decide(&self, changes: &[Change]) -> Result<Vec<Change>, String> {
        let mut gatekeeper = self.4.lock().unwrap();
        let mut messages = self.0.lock().unwrap();
        let mut undo = Vec::new();
        for change in changes {
            let (decisions, key) = match &change.screen {
                Screen::Sender(address) => (&mut gatekeeper.senders, address.trim().to_lowercase()),
                Screen::Domain(domain) => {
                    let domain = domain.trim().trim_start_matches('@').to_lowercase();
                    if is_public_domain(&domain) {
                        return Err(format!(
                            "Anyone can have an address at {domain}, so its senders can only be accepted or blocked one by one."
                        ));
                    }
                    (&mut gatekeeper.domains, domain)
                }
            };
            let previous = match change.decision {
                Some(decision) => decisions.insert(key.clone(), decision),
                None => decisions.remove(&key),
            };
            undo.push(Change {
                screen: change.screen.clone(),
                decision: previous,
            });
            let affected = |m: &Message| match &change.screen {
                Screen::Sender(_) => m.address.eq_ignore_ascii_case(&key),
                Screen::Domain(_) => domain_of(&m.address).as_deref() == Some(key.as_str()),
            };
            for m in messages.iter_mut().filter(|m| affected(m)) {
                let status = gatekeeper.status(&m.address);
                match status.sender.or(status.domain) {
                    Some(Decision::Blocked) => {
                        if m.state == MessageState::Inbox {
                            m.state = MessageState::Blocked;
                            m.screening = false;
                        }
                    }
                    decision => {
                        if m.state == MessageState::Blocked {
                            m.state = MessageState::Inbox;
                        }
                        let new = decision.is_none() && gatekeeper.mode != GatekeeperMode::Off;
                        if !new {
                            m.screening = false;
                        } else if m.state == MessageState::Inbox {
                            m.screening = true;
                        }
                    }
                }
            }
        }
        undo.reverse();
        Ok(undo)
    }

    /// The people matching `query`, as real accounts suggest them.
    pub fn suggest_contacts(&self, query: &str, limit: usize) -> Vec<Contact> {
        let people = self.3.lock().unwrap();
        people
            .suggest_contacts(query, now_ms(), limit)
            .unwrap_or_default()
    }

    pub fn never_suggest(&self, address: &str) {
        let _ = self.3.lock().unwrap().never_suggest(address);
    }

    /// The answer given to message `id`'s invitation.
    pub fn answer(&self, id: i64) -> Option<Answer> {
        self.2.lock().unwrap().get(&id).copied()
    }

    pub fn set_answer(&self, id: i64, answer: Answer) {
        self.2.lock().unwrap().insert(id, answer);
    }

    /// Every message; snoozed ones whose time has come are back in the inbox.
    pub fn list(&self) -> Vec<Message> {
        let mut messages = self.0.lock().unwrap();
        wake_snoozed(&mut messages, now_ms());
        messages.clone()
    }

    pub fn get(&self, id: i64) -> Option<Message> {
        self.0.lock().unwrap().iter().find(|m| m.id == id).cloned()
    }

    pub fn update(&self, id: i64, patch: &Patch) -> Result<Message, String> {
        let mut messages = self.0.lock().unwrap();
        let message = messages
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("no message with id {id}"))?;
        apply(message, patch, &folders())?;
        Ok(message.clone())
    }

    /// Files a sender's mail under `category`, or with `None` as the demo
    /// file has it, like the store. Returns the sender's category before.
    pub fn set_sender_category(
        &self,
        address: &str,
        category: Option<Category>,
    ) -> Option<Category> {
        let key = address.to_lowercase();
        let before = match category {
            Some(c) => self.6.lock().unwrap().insert(key, c),
            None => self.6.lock().unwrap().remove(&key),
        };
        let original = demo_messages(0);
        let mut messages = self.0.lock().unwrap();
        for m in messages
            .iter_mut()
            .filter(|m| m.address.eq_ignore_ascii_case(address))
        {
            m.category = category
                .or_else(|| original.iter().find(|o| o.id == m.id).map(|o| o.category))
                .unwrap_or(m.category);
        }
        before
    }

    /// Shows `label` on a message instead of its own; `None` takes it off.
    pub fn set_auto_label(&self, id: i64, label: Option<AutoLabel>) -> Result<(), String> {
        let mut messages = self.0.lock().unwrap();
        let message = messages
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("no message with id {id}"))?;
        message.auto_label = label;
        Ok(())
    }

    /// Mutes or unmutes a conversation.
    pub fn set_muted(&self, conversation: i64, muted: bool) {
        let mut messages = self.0.lock().unwrap();
        for m in messages
            .iter_mut()
            .filter(|m| m.conversation.unwrap_or(m.id) == conversation)
        {
            m.muted = muted;
        }
    }

    /// Deletes messages for good. Returns how many went.
    pub fn delete_forever(&self, ids: &[i64]) -> usize {
        let mut messages = self.0.lock().unwrap();
        let before = messages.len();
        messages.retain(|m| !ids.contains(&m.id));
        before - messages.len()
    }

    /// Deletes everything in these folders for good: deleted mail for a
    /// trash folder, the mail filed there for others. Returns how many went.
    pub fn empty_folders(&self, ids: &[i64]) -> usize {
        let folders = folders();
        let mut messages = self.0.lock().unwrap();
        let before = messages.len();
        messages.retain(|m| {
            !ids.iter().any(|id| {
                folders.iter().any(|f| {
                    f.id == *id
                        && f.account == m.account
                        && if f.role == Some(FolderRole::Trash) {
                            m.state == MessageState::Deleted
                        } else {
                            m.state == MessageState::Filed && m.folder == Some(f.id)
                        }
                })
            })
        });
        before - messages.len()
    }
}

/// Drafts, like the real ones but in memory.
impl DemoMailbox {
    pub fn save_draft(&self, mut draft: Draft) -> Result<i64, String> {
        let drafts_folder = demo_folders()
            .into_iter()
            .find(|f| account_id(&f.account) == draft.account && f.role == Some(FolderRole::Drafts))
            .ok_or("The demo account has no Drafts folder.")?;
        let address = accounts()
            .into_iter()
            .find(|a| a.id == draft.account)
            .map(|a| a.email)
            .unwrap_or_default();
        let mut messages = self.0.lock().unwrap();
        let id = draft
            .draft_id
            .filter(|id| messages.iter().any(|m| m.id == *id && is_draft(m)))
            .unwrap_or_else(|| messages.iter().map(|m| m.id).max().unwrap_or(0) + 1);
        draft.draft_id = Some(id);
        let saved = Message {
            id,
            account: draft.account,
            category: Category::People,
            state: MessageState::Filed,
            snoozed_until: None,
            unread: false,
            pinned: false,
            priority: false,
            screening: false,
            from: "Me".into(),
            address,
            reply_to: Vec::new(),
            to: drafts::display_list(&draft.to),
            timestamp: now_ms(),
            subject: draft.subject.trim().to_owned(),
            snippet: parse::snippet(&draft.body),
            body: Some(draft.body.split("\n\n").map(str::to_owned).collect()),
            attachment: draft.attachments.first().map(|a| match a {
                OutgoingAttachment::File { name, .. }
                | OutgoingAttachment::Message { name, .. } => name.clone(),
            }),
            folders: vec![drafts_folder.id],
            folder: Some(drafts_folder.id),
            conversation: None,
            returned_at: None,
            aside_at: None,
            muted: false,
            reminder: None,
            invite_kind: None,
            auto_label: None,
            labels: Vec::new(),
            auto_draft: None,
            content_rev: 0,
            unsubscribe: None,
            sign_in_code: None,
        };
        messages.retain(|m| m.id != id);
        messages.push(saved);
        self.1.lock().unwrap().saved.insert(id, draft);
        Ok(id)
    }

    pub fn open_draft(&self, id: i64) -> Option<Draft> {
        if let Some(saved) = self.1.lock().unwrap().saved.get(&id) {
            return Some(saved.clone());
        }
        let m = self.get(id).filter(is_draft)?;
        Some(Draft {
            account: m.account,
            to: m.to.join(", "),
            cc: String::new(),
            bcc: String::new(),
            subject: m.subject,
            body: m.body.unwrap_or_default().join("\n\n"),
            reply_to: None,
            send_at: 0,
            attachments: Vec::new(),
            draft_id: Some(id),
            in_reply_to: None,
            references: None,
            ..Default::default()
        })
    }

    pub fn discard_draft(&self, id: i64) {
        self.0
            .lock()
            .unwrap()
            .retain(|m| m.id != id || !is_draft(m));
        self.1.lock().unwrap().saved.remove(&id);
    }

    /// Pretends to queue a send; the draft it came from waits out of the list.
    pub fn send(&self, draft: &Draft) -> i64 {
        // Ids only need to be unique.
        let id = now_ms();
        let _ = self
            .3
            .lock()
            .unwrap()
            .record_sent(&drafts::sent_to(draft), id);
        let mut messages = self.0.lock().unwrap();
        let saved = draft
            .draft_id
            .and_then(|saved| messages.iter().position(|m| m.id == saved && is_draft(m)))
            .map(|i| messages.remove(i));
        let mut drafts = self.1.lock().unwrap();
        // Two sent within a millisecond still get ids of their own.
        let id = drafts
            .sending
            .keys()
            .next_back()
            .map_or(id, |last| id.max(last + 1));
        drafts.sending.insert(
            id,
            DemoSend {
                draft: draft.clone(),
                saved,
                stored: None,
            },
        );
        id
    }

    /// Undo send: the draft is back. False once it's "delivered".
    pub fn cancel_send(&self, id: i64) -> bool {
        let mut messages = self.0.lock().unwrap();
        let mut drafts = self.1.lock().unwrap();
        if drafts.sending.get(&id).is_none_or(|s| s.stored.is_some()) {
            return false;
        }
        let send = drafts.sending.remove(&id);
        messages.extend(send.and_then(|s| s.saved));
        true
    }

    /// "Delivers" send `id`: its copy is in Sent, in its conversation. False
    /// if it was undone.
    pub fn deliver(&self, id: i64) -> bool {
        let mut messages = self.0.lock().unwrap();
        let mut drafts = self.1.lock().unwrap();
        let Some(send) = drafts.sending.get(&id).filter(|s| s.stored.is_none()) else {
            return false;
        };
        let stored = messages.iter().map(|m| m.id).max().unwrap_or(0) + 1;
        let sent = folders()
            .into_iter()
            .find(|f| f.account == send.draft.account && f.role == Some(FolderRole::Sent))
            .map(|f| f.id);
        let mut copy = sending_row(&messages, id, send).message;
        copy.id = stored;
        copy.timestamp = now_ms();
        copy.folder = sent;
        copy.folders = sent.into_iter().collect();
        messages.push(copy);
        if let Some(send) = drafts.sending.get_mut(&id) {
            send.stored = Some(stored);
        }
        true
    }

    /// The replies being "sent" and those sent, as for real accounts.
    pub fn sending(&self) -> Vec<SendingView> {
        let messages = self.0.lock().unwrap();
        let drafts = self.1.lock().unwrap();
        drafts
            .sending
            .iter()
            .filter(|(_, send)| send.draft.send_later.is_none())
            .map(|(&id, send)| sending_row(&messages, id, send))
            .filter(|row| row.message.conversation.is_some())
            .collect()
    }

    /// `draft` as it reads once it's sent.
    pub fn sent_content(&self, draft: &Draft) -> SentContent {
        let original = draft.reply_to.and_then(|id| self.get(id));
        let original = original.map(|m| Original {
            html: html(m.id),
            from: m.from,
            text: m.body.unwrap_or_default().join("\n\n"),
            ..Default::default()
        });
        SentContent::of(draft, original.as_ref(), draft.account == 2)
    }

    /// What send `id` says.
    pub fn sending_content(&self, id: i64) -> Option<SentContent> {
        let draft = self.1.lock().unwrap().sending.get(&id)?.draft.clone();
        Some(self.sent_content(&draft))
    }

    /// What message `id` says, if it's the copy of one sent in the demo.
    pub fn sent(&self, id: i64) -> Option<SentContent> {
        let draft = {
            let drafts = self.1.lock().unwrap();
            let send = drafts.sending.values().find(|s| s.stored == Some(id))?;
            send.draft.clone()
        };
        Some(self.sent_content(&draft))
    }
}

/// Send `id` as its conversation shows it, in the one of the message it
/// answers if its copy joins that (`spark_mail::sending`).
fn sending_row(messages: &[Message], id: i64, send: &DemoSend) -> SendingView {
    let draft = &send.draft;
    let conversation = draft
        .reply_to
        .and_then(|id| messages.iter().find(|m| m.id == id))
        .filter(|m| m.account == draft.account && same_topic(&m.subject, &draft.subject))
        .map(|m| m.conversation.unwrap_or(m.id));
    let account = accounts().into_iter().find(|a| a.id == draft.account);
    let (name, email) = account.map(|a| (a.name, a.email)).unwrap_or_default();
    sending_view(
        &name,
        &email,
        SendingMail {
            id,
            account_id: draft.account,
            conversation,
            to: drafts::display_list(&draft.to),
            subject: draft.subject.trim().to_owned(),
            snippet: snippet_of(draft),
            attachment: draft.attachments.first().map(|a| match a {
                OutgoingAttachment::File { name, .. }
                | OutgoingAttachment::Message { name, .. } => name.clone(),
            }),
            at: draft.send_at,
            sent: send.stored.is_some(),
            failed: None,
            stored: send.stored,
        },
    )
}

/// In a demo Drafts folder.
fn is_draft(m: &Message) -> bool {
    let drafts: Vec<i64> = demo_folders()
        .into_iter()
        .filter(|f| f.role == Some(FolderRole::Drafts))
        .map(|f| f.id)
        .collect();
    m.folders.iter().any(|id| drafts.contains(id))
}

/// Same rules as `Store::update`.
fn apply(message: &mut Message, patch: &Patch, folders: &[FolderView]) -> Result<(), String> {
    let mut state = patch.state;
    let mut home = message.folder;
    if let Some(id) = patch.folder {
        let folder = folders
            .iter()
            .find(|f| f.id == id)
            .ok_or("That folder is gone.")?;
        if folder.account != message.account {
            return Err("An email can only be moved to a folder of its own account.".into());
        }
        if !folder.selectable {
            return Err("That folder only holds other folders.".into());
        }
        state = Some(match folder.role {
            Some(FolderRole::Archive) => MessageState::Done,
            Some(FolderRole::Trash) => MessageState::Deleted,
            _ => {
                home = Some(id);
                MessageState::Filed
            }
        });
    }
    if let Some(at) = patch.returned_at {
        message.returned_at = Some(at);
    }
    if let Some(state) = state {
        message.aside_at = match state {
            MessageState::Aside => message
                .aside_at
                .or(patch.aside_at)
                .or_else(|| Some(now_ms())),
            _ => None,
        };
        message.state = state;
        message.snoozed_until = None;
    }
    if let Some(until) = patch.snoozed_until {
        message.snoozed_until = Some(until);
    }
    if let Some(unread) = patch.unread {
        message.unread = unread;
    }
    if let Some(pinned) = patch.pinned {
        message.pinned = pinned;
    }
    if let Some(priority) = patch.priority {
        message.priority = priority;
    }
    // Listed in its home folder only, as after a folder sync.
    let home = home.filter(|_| message.state == MessageState::Filed);
    if home != message.folder {
        message.folders.retain(|f| Some(*f) != message.folder);
        if let Some(home) = home.filter(|f| !message.folders.contains(f)) {
            message.folders.push(home);
        }
        message.folder = home;
    }
    Ok(())
}

fn wake_snoozed(messages: &mut [Message], now: i64) {
    for m in messages {
        if m.state == MessageState::Snoozed && m.snoozed_until.is_some_and(|t| t <= now) {
            m.state = MessageState::Inbox;
            m.snoozed_until = None;
            m.returned_at = Some(now);
            m.unread = true;
        }
    }
}

/// Parses the demo file, dating each message `ageMinutes` before `now_ms`.
fn demo_messages(now_ms: i64) -> Vec<Message> {
    let entries: Vec<DemoEntry> = serde_json::from_str(include_str!("../../demo/mailbox.json"))
        .expect("demo/mailbox.json is valid");
    let folders = demo_folders();
    entries
        .into_iter()
        .map(|e| Message {
            id: e.id,
            account: account_id(&e.account),
            folders: folders
                .iter()
                .filter(|f| f.members.contains(&e.id))
                .map(|f| f.id)
                .collect(),
            folder: None,
            category: e.category,
            state: e.state,
            snoozed_until: None,
            unread: e.unread,
            pinned: e.pinned,
            priority: e.priority,
            screening: e.screening,
            from: e.from,
            address: e.address,
            reply_to: Vec::new(),
            to: e.to,
            timestamp: now_ms - e.age_minutes * 60_000,
            subject: e.subject,
            snippet: e.snippet,
            body: Some(e.body),
            attachment: e.attachment,
            conversation: e.conversation,
            returned_at: None,
            aside_at: None,
            muted: false,
            reminder: None,
            invite_kind: e.invite.map(|i| kind_name(i.kind)),
            auto_label: e.auto_label,
            labels: Vec::new(),
            auto_draft: e.auto_draft,
            content_rev: 0,
            unsubscribe: None,
            sign_in_code: e.sign_in_code,
        })
        .collect()
}

/// An invite's kind as the UI names it ("invitation", "reply", …).
fn kind_name(kind: Kind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The demo auto-draft `id`: the email it replies to and the replies it
/// offers.
pub fn auto_draft(id: i64) -> Option<(i64, Vec<DraftOption>)> {
    let entries: Vec<DemoEntry> = serde_json::from_str(include_str!("../../demo/mailbox.json"))
        .expect("demo/mailbox.json is valid");
    let options = entries
        .iter()
        .find(|e| e.id == id)?
        .auto_draft_options
        .clone();
    let replies_to = entries.iter().find(|e| e.auto_draft == Some(id))?.id;
    Some((replies_to, options))
}

/// The HTML of demo message `id`, if it has one.
pub fn html(id: i64) -> Option<String> {
    static HTML: OnceLock<HashMap<i64, String>> = OnceLock::new();
    HTML.get_or_init(|| {
        let entries: Vec<DemoEntry> = serde_json::from_str(include_str!("../../demo/mailbox.json"))
            .expect("demo/mailbox.json is valid");
        entries
            .into_iter()
            .filter_map(|e| Some((e.id, e.html?)))
            .collect()
    })
    .get(&id)
    .cloned()
}

/// The card for demo message `id`'s invite, if it has one, as the user
/// `me` sees it, with `answer` theirs.
pub fn invite(id: i64, me: &str, answer: Option<Answer>) -> Option<Card> {
    static INVITES: OnceLock<HashMap<i64, DemoInvite>> = OnceLock::new();
    let invite = INVITES
        .get_or_init(|| {
            let entries: Vec<DemoEntry> =
                serde_json::from_str(include_str!("../../demo/mailbox.json"))
                    .expect("demo/mailbox.json is valid");
            entries
                .into_iter()
                .filter_map(|e| Some((e.id, e.invite?)))
                .collect()
        })
        .get(&id)?
        .clone();
    // On the half hour, like real meetings.
    const HALF_HOUR: i64 = 30 * 60_000;
    let start = (now_ms() + invite.start_minutes * 60_000) / HALF_HOUR * HALF_HOUR;
    let mut attendees = invite.attendees;
    if let Some(mine) = attendees.iter_mut().find(|a| a.address == me) {
        mine.answer = answer.or(mine.answer);
    }
    let invitation = invite.kind == Kind::Invitation;
    Some(Card {
        kind: invite.kind,
        summary: invite.summary,
        start,
        end: Some(start + invite.minutes * 60_000),
        all_day: false,
        floating: false,
        repeats: false,
        location: invite.location,
        description: invite.description,
        call_link: invite.call_link,
        can_answer: invitation && invite.organizer.address != me,
        organizer: Some(invite.organizer),
        attendees,
        canceled: invite.kind == Kind::Cancellation,
        answer: answer.filter(|_| invitation),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MS: i64 = 1_790_000_000_000;

    /// The demo's sign-in codes are the ones sync would find, and its other
    /// mail has none.
    #[test]
    fn demo_sign_in_codes_are_what_sync_finds() {
        let entries: Vec<DemoEntry> =
            serde_json::from_str(include_str!("../../demo/mailbox.json")).unwrap();
        assert!(entries.iter().any(|e| e.sign_in_code.is_some()));
        for e in entries {
            let found =
                spark_mail::sign_in_code::find(&e.subject, &e.body.join("\n\n"), e.html.as_deref());
            assert_eq!(found, e.sign_in_code, "demo email {}: {}", e.id, e.subject);
        }
    }

    #[test]
    fn demo_mailbox_parses_with_defaults() {
        let messages = demo_messages(NOW_MS);
        assert!(messages.len() >= 12);
        // Mail is in the inbox unless it says otherwise, and filed mail is in a folder.
        assert!(messages.iter().any(|m| m.state == MessageState::Inbox));
        assert!(
            messages
                .iter()
                .all(|m| m.state != MessageState::Filed || !m.folders.is_empty())
        );
        // Replies share a conversation with what they answer; a few emails have HTML.
        assert!(
            messages
                .iter()
                .any(|m| m.conversation.is_some_and(|c| c != m.id))
        );
        assert!(messages.iter().any(|m| html(m.id).is_some()));
        assert!(
            messages
                .iter()
                .any(|m| m.state == MessageState::Filed && !m.to.is_empty())
        );
        assert!(messages.iter().any(|m| m.screening));
        assert!(messages.iter().any(|m| m.priority));
        assert!(messages.iter().any(|m| m.account == 2));
    }

    #[test]
    fn priority_senders_change_all_or_nothing_and_undo() {
        let demo = DemoMailbox::load();
        let mail = demo.list();
        let own = accounts()[0].email.clone();
        // Someone none of whose mail is Priority yet.
        let sender = mail
            .iter()
            .map(|m| m.address.clone())
            .find(|a| *a != own && mail.iter().all(|m| m.address != *a || !m.priority))
            .unwrap();
        assert!(
            demo.prioritize_senders(&[sender.clone(), own], true)
                .is_err()
        );
        assert!(demo.priority_senders().is_empty());
        assert!(
            demo.list()
                .iter()
                .all(|m| m.address != sender || !m.priority)
        );

        let undo = demo
            .prioritize_senders(std::slice::from_ref(&sender), true)
            .unwrap();
        assert_eq!(demo.priority_senders(), [sender.to_lowercase()]);
        assert!(
            demo.list()
                .iter()
                .all(|m| m.address != sender || m.priority)
        );
        demo.undo_prioritize(&undo);
        assert!(demo.priority_senders().is_empty());
        assert!(
            demo.list()
                .iter()
                .all(|m| m.address != sender || !m.priority)
        );
    }

    #[test]
    fn demo_folders_hold_mail_of_their_own_account() {
        let messages = demo_messages(NOW_MS);
        let folders = folders();
        assert!(folders.iter().any(|f| f.parent.is_some()));
        assert!(folders.iter().any(|f| f.role == Some(FolderRole::Sent)));
        for m in &messages {
            for id in &m.folders {
                let folder = folders.iter().find(|f| f.id == *id).expect("a demo folder");
                assert_eq!(
                    folder.account, m.account,
                    "message {} in {}",
                    m.id, folder.name
                );
            }
        }
        assert!(messages.iter().any(|m| !m.folders.is_empty()));
    }

    #[test]
    fn demo_drafts_open_save_and_send() {
        let demo = DemoMailbox::load();
        let listed = demo.list();
        let draft = listed.iter().find(|m| is_draft(m)).expect("a demo draft");
        let mut opened = demo.open_draft(draft.id).unwrap();
        assert_eq!(opened.draft_id, Some(draft.id));
        assert_eq!(opened.to, draft.to.join(", "));
        assert!(
            demo.open_draft(listed.iter().find(|m| !is_draft(m)).unwrap().id)
                .is_none()
        );

        // Saved again: the same row, with the new text.
        opened.body = "Edited\n\nThanks".into();
        assert_eq!(demo.save_draft(opened.clone()).unwrap(), draft.id);
        let saved = demo.get(draft.id).unwrap();
        assert_eq!(saved.body.unwrap(), ["Edited", "Thanks"]);
        assert_eq!(demo.open_draft(draft.id).unwrap().body, "Edited\n\nThanks");

        // A new one goes into its account's Drafts.
        let new = demo
            .save_draft(Draft {
                draft_id: None,
                account: 1,
                ..opened.clone()
            })
            .unwrap();
        assert!(is_draft(&demo.get(new).unwrap()));

        // Sending hides it until the undo window passes; undo brings it back.
        let outbox = demo.send(&opened);
        assert!(demo.get(draft.id).is_none());
        assert!(demo.cancel_send(outbox));
        assert!(demo.get(draft.id).is_some());
        demo.discard_draft(draft.id);
        assert!(demo.get(draft.id).is_none());
    }

    #[test]
    fn a_demo_reply_is_in_its_conversation_from_send_on() {
        let demo = DemoMailbox::load();
        let original = demo.list().into_iter().find(|m| !is_draft(m)).unwrap();
        let conversation = original.conversation.unwrap_or(original.id);
        let reply = Draft {
            account: original.account,
            to: original.address.clone(),
            subject: format!("Re: {}", original.subject),
            body: "Sounds good.".into(),
            body_html: Some("<div>Sounds <b>good</b>.</div>".into()),
            reply_to: Some(original.id),
            send_at: now_ms(),
            ..Default::default()
        };
        // Taken back, it's gone from there.
        let undone = demo.send(&reply);
        assert!(demo.cancel_send(undone));
        assert!(!demo.deliver(undone));
        assert!(demo.sending().is_empty());

        let id = demo.send(&reply);
        let row = demo.sending().remove(0);
        assert_eq!((row.id, row.sent, row.stored), (id, false, None));
        assert_eq!(row.message.conversation, Some(conversation));
        assert!(demo.deliver(id));
        assert!(!demo.cancel_send(id), "too late");
        let stored = demo.sending()[0].stored.unwrap();
        let copy = demo.get(stored).unwrap();
        assert_eq!(copy.conversation, Some(conversation));
        assert_eq!(copy.snippet, "Sounds good.");
        assert!(!copy.folders.is_empty() && !is_draft(&copy));
        let content = demo.sent(stored).unwrap();
        assert!(content.html.unwrap().contains("Sounds <b>good</b>"));
        assert_eq!(demo.sent(original.id), None);

        // A new email has no conversation to be in.
        demo.send(&Draft {
            reply_to: None,
            ..reply
        });
        assert_eq!(demo.sending().len(), 1);
    }

    #[test]
    fn ages_become_timestamps_before_load_time() {
        let raw: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../demo/mailbox.json")).unwrap();
        let messages = demo_messages(NOW_MS);
        for (entry, message) in raw.iter().zip(&messages) {
            let age = entry["ageMinutes"]
                .as_i64()
                .expect("every entry has ageMinutes");
            assert_eq!(message.timestamp, NOW_MS - age * 60_000);
        }

        let json = serde_json::to_value(&messages[0]).unwrap();
        assert_eq!(json["timestamp"], messages[0].timestamp);
        assert!(json.get("ageMinutes").is_none());
    }

    #[test]
    fn demo_invitations_can_be_answered() {
        let card = invite(26, "me@outlook.com", None).unwrap();
        assert!(card.can_answer && card.answer.is_none());
        assert!(card.start > now_ms(), "it's coming up");
        let card = invite(26, "me@outlook.com", Some(Answer::Tentative)).unwrap();
        assert_eq!(card.answer, Some(Answer::Tentative));
        assert_eq!(
            card.attendees[0].answer,
            Some(Answer::Tentative),
            "your own chip shows it"
        );
        let reply = invite(27, "me@gmail.com", None).unwrap();
        assert_eq!(reply.kind, Kind::Reply);
        assert!(!reply.can_answer);
        assert!(invite(1, "me@gmail.com", None).is_none());
    }

    #[test]
    fn snoozed_mail_wakes_up_unread() {
        let mut messages = demo_messages(NOW_MS);
        apply(
            &mut messages[0],
            &Patch {
                state: Some(MessageState::Snoozed),
                snoozed_until: Some(NOW_MS + 1_000),
                unread: Some(false),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        wake_snoozed(&mut messages, NOW_MS);
        assert_eq!(messages[0].state, MessageState::Snoozed);
        wake_snoozed(&mut messages, NOW_MS + 1_000);
        assert_eq!(messages[0].state, MessageState::Inbox);
        assert!(messages[0].unread);
        assert_eq!(messages[0].snoozed_until, None);

        apply(
            &mut messages[0],
            &Patch {
                state: Some(MessageState::Done),
                ..Default::default()
            },
            &[],
        )
        .unwrap();
        assert_eq!(messages[0].state, MessageState::Done);
    }

    #[test]
    fn demo_mail_moves_between_folders_and_back() {
        let folders = folders();
        let mut messages = demo_messages(NOW_MS);
        // The flight (Personal) is in the inbox, labelled Travel.
        let flight = messages.iter_mut().find(|m| m.id == 14).unwrap();
        assert_eq!(
            (flight.state, flight.folders.clone()),
            (MessageState::Inbox, vec![101])
        );
        let to = |folder: i64| Patch {
            folder: Some(folder),
            ..Default::default()
        };

        apply(flight, &to(102), &folders).unwrap();
        assert_eq!(flight.state, MessageState::Filed);
        assert_eq!(
            (flight.folder, flight.folders.clone()),
            (Some(102), vec![101, 102])
        );
        apply(flight, &to(104), &folders).unwrap();
        assert_eq!(
            (flight.folder, flight.folders.clone()),
            (Some(104), vec![101, 104])
        );

        // Undo sends the old values back.
        let back = Patch {
            state: Some(MessageState::Filed),
            folder: Some(102),
            ..Default::default()
        };
        apply(flight, &back, &folders).unwrap();
        assert_eq!(
            (flight.folder, flight.folders.clone()),
            (Some(102), vec![101, 102])
        );
        let inbox = Patch {
            state: Some(MessageState::Inbox),
            ..Default::default()
        };
        apply(flight, &inbox, &folders).unwrap();
        assert_eq!((flight.state, flight.folder), (MessageState::Inbox, None));
        assert_eq!(flight.folders, [101]);

        // Only folders of its own account.
        let err = apply(flight, &to(201), &folders).unwrap_err();
        assert!(err.contains("own account"), "{err}");
        assert_eq!(flight.state, MessageState::Inbox);
    }
}
