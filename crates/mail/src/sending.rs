//! Emails on their way out, as their conversations show them: from Send
//! until their copy in the Sent folder is stored here. The server files that
//! copy, or the engine does (`Engine::file_sent_copies`), and a sync brings
//! it back seconds after the email went out, so what went out lately is
//! kept here meanwhile, in memory: a restart starts with a sync of its own.

use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use spark_store::{AccountKind, Store, same_topic};

use crate::draft::{Draft, Original, OutgoingAttachment};
use crate::engine::Engine;
use crate::graph::OUTLOOK_BODY;
use crate::{Result, drafts, parse, signature, trackers};

/// How long an email is still told of once its copy is stored
/// (`SendingMail::stored`), for every window to hear of it.
const STORED_KEPT: Duration = Duration::from_secs(10 * 60);
/// How many emails wait for their copies at most, the newest kept: an
/// account whose server won't keep them never gets any.
const SENT_KEPT: usize = 100;
/// How much of two snippets has to agree for them to be the same email's.
const SAME_SNIPPET: usize = 40;

/// An email on its way out, or sent lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendingMail {
    /// Its outbox id.
    pub id: i64,
    pub account_id: i64,
    /// The conversation it answers in, and its copy will join; none for a
    /// new one.
    pub conversation: Option<i64>,
    pub to: Vec<String>,
    pub subject: String,
    pub snippet: String,
    /// The first attached file's name.
    pub attachment: Option<String>,
    /// When it went out, or is to be tried (Unix ms).
    pub at: i64,
    /// The server took it.
    pub sent: bool,
    /// Why its last try failed, while it's failing on the network: it's
    /// tried again.
    pub failed: Option<String>,
    /// Its copy, once stored.
    pub stored: Option<i64>,
}

/// An email that went out, until its copy is stored and a little longer.
pub(crate) struct SentLately {
    id: i64,
    account_id: i64,
    draft: Arc<Draft>,
    /// The email it answers.
    reply_to: Option<i64>,
    /// Bare, if the server said it.
    message_id: Option<String>,
    sent_at: i64,
    /// The newest message stored when it went out: its copy is newer.
    newest: i64,
    /// Its copy, and when that was found.
    stored: Option<(i64, Instant)>,
    /// The server filed that copy itself, under another Message-ID.
    renamed: bool,
}

/// A draft as it reads once it's sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentContent {
    pub text: String,
    /// Its images still in it, as `data:` URLs.
    pub html: Option<String>,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub attachments: Vec<OutgoingAttachment>,
}

impl SentContent {
    /// `draft`, quoting the `original` it answers, as an account of
    /// Microsoft's (`outlook`) or another sends it.
    pub fn of(draft: &Draft, original: Option<&Original>, outlook: bool) -> Self {
        let bodies = draft.sent_bodies(original, outlook.then_some(OUTLOOK_BODY));
        Self {
            text: bodies.text,
            html: bodies.html.map(|html| trackers::strip(&html).into_owned()),
            to: drafts::display_list(&draft.to),
            cc: drafts::display_list(&draft.cc),
            attachments: draft.attachments.clone(),
        }
    }
}

impl Engine {
    /// Notes that send `id` went out, with the store held as it leaves the
    /// outbox, so it's always in one or the other.
    pub(crate) fn went_out(
        &self,
        store: &Store,
        id: i64,
        draft: &Draft,
        reply_to: Option<i64>,
        message_id: Option<&str>,
        sent_at: i64,
    ) -> Result<()> {
        let newest = store.newest_message()?;
        let mut sent = self.sent_lately_lock();
        sent.push(SentLately {
            id,
            account_id: draft.account,
            draft: Arc::new(draft.clone()),
            reply_to,
            message_id: message_id.map(parse::bare_id),
            sent_at,
            newest,
            stored: None,
            renamed: false,
        });
        let over = sent.len().saturating_sub(SENT_KEPT);
        sent.drain(..over);
        Ok(())
    }

    /// The emails on their way out in `store` (this engine's, held, so they
    /// agree with the messages read with it), in the order they were sent:
    /// not those waiting for their Send Later time.
    pub fn sending_mail(&self, store: &Store) -> Result<Vec<SendingMail>> {
        self.find_sent_copies(store)?;
        let mut mail: Vec<SendingMail> = self
            .sent_lately_lock()
            .iter()
            .map(|s| {
                let mut row = row(store, s.id, s.account_id, &s.draft, s.reply_to, s.sent_at)?;
                row.sent = true;
                row.stored = s.stored.map(|(id, _)| id);
                Ok(row)
            })
            .collect::<Result<_>>()?;
        let going = store.outbox_going()?;
        let failing = self.failing_errors();
        for send in going {
            // Unreadable, it's told of as failed when it's tried.
            let Ok(draft) = serde_json::from_str::<Draft>(&send.draft) else {
                continue;
            };
            let reply_to = answers(store, send.account_id, &draft);
            let mut row = row(
                store,
                send.id,
                send.account_id,
                &draft,
                reply_to,
                send.send_at,
            )?;
            row.failed = failing.get(&send.id).cloned();
            mail.push(row);
        }
        Ok(mail)
    }

    /// Finds the copies stored since of emails sent lately, and forgets the
    /// ones found a while ago. A copy has its email's Message-ID, unless the
    /// server gave it another: then it's one that reads the same in Sent.
    fn find_sent_copies(&self, store: &Store) -> Result<()> {
        let mut sent = self.sent_lately_lock();
        sent.retain(|s| s.stored.is_none_or(|(_, at)| at.elapsed() < STORED_KEPT));
        for i in 0..sent.len() {
            if sent[i].stored.is_some() {
                continue;
            }
            let mut copy = match &sent[i].message_id {
                Some(id) => store.sent_copy_of(sent[i].account_id, id)?,
                None => None,
            };
            let renamed = copy.is_none();
            if renamed {
                let s = &sent[i];
                let snippet = snippet_of(&s.draft);
                copy = store
                    .sent_since(s.account_id, s.newest, s.draft.subject.trim())?
                    .into_iter()
                    .find(|(id, message_id, theirs)| {
                        // Not another one's: two alike can go one after the other.
                        let others = sent.iter().any(|o| {
                            o.id != s.id
                                && (o.stored.is_some_and(|(stored, _)| stored == *id)
                                    || (o.message_id.is_some() && o.message_id == *message_id))
                        });
                        !others && same_start(&snippet, theirs)
                    })
                    .map(|(id, ..)| id);
            }
            sent[i].stored = copy.map(|id| (id, Instant::now()));
            sent[i].renamed = renamed && copy.is_some();
        }
        Ok(())
    }

    /// Whether the server filed its own copy of the email sent with this
    /// Message-ID under another one, by which it isn't found there.
    pub(crate) fn filed_renamed(&self, store: &Store, message_id: &str) -> Result<bool> {
        self.find_sent_copies(store)?;
        let id = parse::bare_id(message_id);
        let sent = self.sent_lately_lock();
        Ok(sent
            .iter()
            .any(|s| s.renamed && s.message_id.as_ref() == Some(&id)))
    }

    /// What send `id` says, while it's on its way out or was sent lately.
    pub fn sending_content(&self, id: i64) -> Result<Option<SentContent>> {
        let queued = self.store().outbox_draft(id)?;
        let draft = match queued.and_then(|json| serde_json::from_str(&json).ok()) {
            Some(draft) => Arc::new(draft),
            None => {
                let sent = self.sent_lately_lock();
                match sent.iter().find(|s| s.id == id) {
                    Some(s) => s.draft.clone(),
                    None => return Ok(None),
                }
            }
        };
        self.sent_content(&draft).map(Some)
    }

    /// `draft` as it reads once it's sent: its body, signature and quote,
    /// as they're cleaned for sending.
    pub fn sent_content(&self, draft: &Draft) -> Result<SentContent> {
        let kind = self.store().account(draft.account)?.map(|a| a.kind);
        let original = match draft.reply_to {
            Some(id) => self.original(id)?.map(|(original, _)| original),
            None => None,
        };
        Ok(SentContent::of(
            draft,
            original.as_ref(),
            kind == Some(AccountKind::Microsoft),
        ))
    }

    fn sent_lately_lock(&self) -> MutexGuard<'_, Vec<SentLately>> {
        self.sent_lately
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The stored email `draft` replies to: the one it quotes, or, for one
/// written elsewhere with the quote in its text already, the one its
/// In-Reply-To names.
pub(crate) fn answers(store: &Store, account_id: i64, draft: &Draft) -> Option<i64> {
    if draft.reply_to.is_some() {
        return draft.reply_to;
    }
    let original = draft.in_reply_to.as_deref()?;
    let bare = parse::bare_id(original);
    [bare.as_str(), original]
        .into_iter()
        .find_map(|id| store.find_message_id(account_id, id).ok().flatten())
        .filter(|found| Some(*found) != draft.draft_id)
}

fn row(
    store: &Store,
    id: i64,
    account_id: i64,
    draft: &Draft,
    reply_to: Option<i64>,
    at: i64,
) -> Result<SendingMail> {
    // Its copy joins the conversation as any reply does: in the same account,
    // with the same subject but for its prefixes.
    let original = match reply_to {
        Some(original) => store.message(original)?,
        None => None,
    };
    Ok(SendingMail {
        id,
        account_id,
        conversation: original
            .filter(|o| o.account_id == account_id && same_topic(&o.subject, &draft.subject))
            .map(|o| o.conversation),
        to: drafts::display_list(&draft.to),
        subject: draft.subject.trim().to_owned(),
        snippet: snippet_of(draft),
        attachment: draft.attachments.first().map(|a| match a {
            OutgoingAttachment::File { name, .. } | OutgoingAttachment::Message { name, .. } => {
                name.clone()
            }
        }),
        at,
        sent: false,
        failed: None,
        stored: None,
    })
}

/// The list's preview of what `draft` says, as its copy will have it.
pub fn snippet_of(draft: &Draft) -> String {
    let signature = draft.signature.as_deref().map(signature::text);
    let parts = [Some(&draft.body), signature.as_ref(), draft.quote.as_ref()];
    let text: Vec<&str> = parts.into_iter().flatten().map(String::as_str).collect();
    parse::snippet(&text.join("\n"))
}

/// Whether two snippets start alike: servers and the parser space words
/// differently.
fn same_start(a: &str, b: &str) -> bool {
    let start = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .take(SAME_SNIPPET)
            .collect::<String>()
    };
    start(a) == start(b)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use spark_store::{Account, FolderRole, Incoming, NewAccount, RemoteFolder};

    use super::*;
    use crate::engine::Secrets;

    struct NoSecrets;

    impl Secrets for NoSecrets {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    /// An engine with an account, its Sent and Drafts folders, and an email
    /// from Ana in its inbox (its id).
    fn setup() -> (Engine, Account, i64) {
        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@example.com",
                name: "Me",
                label: "Test",
                config: "{}",
            })
            .unwrap();
        let folder = |name: &str, role| RemoteFolder {
            remote_id: name.into(),
            parent: None,
            name: name.into(),
            role: Some(role),
            selectable: true,
        };
        store
            .replace_folders(
                account.id,
                &[
                    folder("Sent", FolderRole::Sent),
                    folder("Drafts", FolderRole::Drafts),
                ],
            )
            .unwrap();
        let ana = Incoming {
            account_id: account.id,
            message_id: Some("plan@example.com".into()),
            from_name: "Ana".into(),
            from_address: "ana@example.com".into(),
            subject: "Plan".into(),
            text: "Shall we?".into(),
            date: 1_000,
            ..Default::default()
        };
        store.add_incoming(&ana, false).unwrap();
        let ana = store.find_message_id(account.id, "plan@example.com");
        let ana = ana.unwrap().unwrap();
        let engine = Engine::new(Arc::new(Mutex::new(store)), Arc::new(NoSecrets));
        (engine, account, ana)
    }

    fn reply(account: &Account, original: i64) -> Draft {
        Draft {
            account: account.id,
            to: "Ana <ana@example.com>".into(),
            subject: "Re: Plan".into(),
            body: "Yes, on Friday.".into(),
            body_html: Some("<div>Yes, on <b>Friday</b>.</div>".into()),
            reply_to: Some(original),
            send_at: 5_000,
            ..Default::default()
        }
    }

    fn queue(engine: &Engine, draft: &Draft) -> i64 {
        let json = serde_json::to_string(draft).unwrap();
        let mut store = engine.store();
        store
            .queue_send(draft.account, &json, draft.send_at, &[])
            .unwrap()
    }

    /// `id` goes out, as the engine settles it.
    fn go(engine: &Engine, id: i64, draft: &Draft, message_id: Option<&str>) {
        let store = engine.store();
        store.finish_send(id).unwrap();
        engine
            .went_out(&store, id, draft, draft.reply_to, message_id, 6_000)
            .unwrap();
    }

    /// A sync brings `draft`'s copy back to `folder`; its id.
    fn arrives(engine: &Engine, folder: FolderRole, draft: &Draft, message_id: &str) -> i64 {
        let mut store = engine.store();
        let folders = store.folders().unwrap();
        let folder = folders.iter().find(|f| f.role == Some(folder)).unwrap().id;
        let copy = Incoming {
            account_id: draft.account,
            message_id: Some(message_id.into()),
            in_reply_to: Some("plan@example.com".into()),
            from_name: "Me".into(),
            from_address: "me@example.com".into(),
            subject: draft.subject.clone(),
            snippet: parse::snippet(&draft.body),
            text: draft.body.clone(),
            date: 6_000,
            ..Default::default()
        };
        store.add_folder_message(folder, &copy).unwrap();
        store
            .find_message_id(draft.account, message_id)
            .unwrap()
            .unwrap()
    }

    fn sending(engine: &Engine) -> Vec<SendingMail> {
        engine.sending_mail(&engine.store()).unwrap()
    }

    #[test]
    fn a_reply_is_in_its_conversation_from_send_until_its_copy_is() {
        let (engine, account, ana) = setup();
        let draft = reply(&account, ana);
        let id = queue(&engine, &draft);
        let conversation = engine.store().message(ana).unwrap().unwrap().conversation;
        let queued = SendingMail {
            id,
            account_id: account.id,
            conversation: Some(conversation),
            to: vec!["Ana <ana@example.com>".into()],
            subject: "Re: Plan".into(),
            snippet: "Yes, on Friday.".into(),
            attachment: None,
            at: 5_000,
            sent: false,
            failed: None,
            stored: None,
        };
        assert_eq!(sending(&engine), std::slice::from_ref(&queued));

        go(&engine, id, &draft, Some("<reply@example.com>"));
        let sent = SendingMail {
            at: 6_000,
            sent: true,
            ..queued
        };
        assert_eq!(sending(&engine), std::slice::from_ref(&sent));

        // The copy is in the conversation, and it's told which one it is.
        let copy = arrives(&engine, FolderRole::Sent, &draft, "reply@example.com");
        let stored = SendingMail {
            stored: Some(copy),
            ..sent
        };
        assert_eq!(sending(&engine), std::slice::from_ref(&stored));
        let copy = engine.store().message(copy).unwrap().unwrap();
        assert_eq!(copy.conversation, conversation);

        // Deleted meanwhile, it isn't looked for again: it doesn't come back.
        engine.store().remove_messages(&[copy.id]).unwrap();
        assert_eq!(sending(&engine), [stored]);
    }

    #[test]
    fn a_send_taken_back_or_scheduled_is_not_on_its_way() {
        let (engine, account, ana) = setup();
        let id = queue(&engine, &reply(&account, ana));
        assert!(engine.store().cancel_send(id).unwrap());
        assert_eq!(sending(&engine), []);

        let later = Draft {
            send_later: Some(crate::draft::SendLater {
                key: "custom".into(),
                at: 9_000,
            }),
            ..reply(&account, ana)
        };
        let id = queue(&engine, &later);
        assert_eq!(sending(&engine), []);
        // Send Now, in the Scheduled list.
        assert!(engine.store().reschedule_send(id, None, 7_000).unwrap());
        assert_eq!(sending(&engine).len(), 1);
    }

    #[test]
    fn mail_whose_copy_joins_no_conversation_has_none() {
        let (engine, account, ana) = setup();
        let new = Draft {
            reply_to: None,
            ..reply(&account, ana)
        };
        let renamed = Draft {
            subject: "Lunch".into(),
            ..reply(&account, ana)
        };
        for draft in [&new, &renamed] {
            queue(&engine, draft);
        }
        // A reply written elsewhere only names what it answers.
        let elsewhere = Draft {
            in_reply_to: Some("<plan@example.com>".into()),
            ..new.clone()
        };
        queue(&engine, &elsewhere);
        let conversations: Vec<bool> = sending(&engine)
            .iter()
            .map(|m| m.conversation.is_some())
            .collect();
        assert_eq!(conversations, [false, false, true]);
    }

    #[test]
    fn a_copy_the_server_gave_another_id_is_found_by_what_it_says() {
        let (engine, account, ana) = setup();
        // Two alike, one after the other.
        let draft = reply(&account, ana);
        let first = queue(&engine, &draft);
        let second = queue(&engine, &draft);
        go(&engine, first, &draft, Some("<first@example.com>"));
        go(&engine, second, &draft, Some("<second@example.com>"));
        // Another in Sent that reads differently isn't either's.
        let other = Draft {
            body: "Rather on Monday.".into(),
            ..draft.clone()
        };
        arrives(&engine, FolderRole::Sent, &other, "other@example.com");
        assert!(sending(&engine).iter().all(|m| m.stored.is_none()));

        // The first's own copy isn't taken for the second's.
        let copy = arrives(&engine, FolderRole::Sent, &draft, "first@example.com");
        let stored = |engine: &Engine| -> Vec<Option<i64>> {
            sending(engine).iter().map(|m| m.stored).collect()
        };
        assert_eq!(stored(&engine), [Some(copy), None]);
        let renamed = arrives(&engine, FolderRole::Sent, &draft, "x@server.example");
        assert_eq!(stored(&engine), [Some(copy), Some(renamed)]);

        // Only the one it can't find by its own ID isn't for the app to file.
        let store = engine.store();
        let filed = |id: &str| engine.filed_renamed(&store, id).unwrap();
        assert!(filed("<second@example.com>"));
        assert!(!filed("<first@example.com>"));
    }

    #[test]
    fn a_draft_with_its_id_is_not_its_copy() {
        let (engine, account, ana) = setup();
        let draft = reply(&account, ana);
        let id = queue(&engine, &draft);
        go(&engine, id, &draft, Some("<reply@example.com>"));
        arrives(&engine, FolderRole::Drafts, &draft, "reply@example.com");
        assert_eq!(sending(&engine)[0].stored, None);
    }

    #[test]
    fn it_reads_as_it_will_once_it_is_sent() {
        let (engine, account, ana) = setup();
        let draft = Draft {
            cc: "bo@example.com".into(),
            signature: Some("<p>Best, Me</p>".into()),
            attachments: vec![OutgoingAttachment::File {
                path: "/tmp/plan.pdf".into(),
                name: "plan.pdf".into(),
                size: 3,
            }],
            ..reply(&account, ana)
        };
        let id = queue(&engine, &draft);
        let content = engine.sending_content(id).unwrap().unwrap();
        assert_eq!(content, engine.sent_content(&draft).unwrap());
        assert_eq!(content.to, ["Ana <ana@example.com>"]);
        assert_eq!(content.cc, ["bo@example.com"]);
        assert_eq!(content.attachments, draft.attachments);
        let html = content.html.unwrap();
        for part in ["<b>Friday</b>", "Best, Me", "Ana wrote:", "Shall we?"] {
            assert!(html.contains(part), "{part} in {html}");
        }

        go(&engine, id, &draft, None);
        assert!(engine.sending_content(id).unwrap().is_some());
        assert!(engine.sending_content(id + 1).unwrap().is_none());
    }
}
