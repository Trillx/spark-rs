//! Writing mail on a phone: what a message starts as, its attachments, and
//! sending it or keeping it in Drafts.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spark_mail::answer::Answer;
use spark_mail::attachment::mime_for;
use spark_mail::draft::{self, Draft, OutgoingAttachment};
use spark_mail::{Error, QueuedChange, Result, drafts, sending, signature, trackers};
use spark_store::{Account, DraftFile, DraftSend, OutboxFile, QueuedDraft, Store, now_ms};

use crate::files::{private_dir, write_private};
use crate::sync::Server;

/// The longest the user can have to undo a send.
const UNDO_MAX_MS: i64 = 60_000;
/// How long a file that was attached stays for a message to be finished.
const UPLOADS_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Files attached on a phone, until their message is sent or in Drafts. The
/// app knows each by its name here, which stands in for the path a draft of
/// the desktop app has.
pub struct Uploads(PathBuf);

impl Uploads {
    pub fn new(dir: PathBuf) -> Self {
        Self(dir)
    }

    /// Keeps a file, and returns its name.
    pub fn add(&self, bytes: &[u8]) -> Result<String> {
        let failed = |e: String| Error::Config(format!("Your server couldn't keep the file: {e}"));
        private_dir(&self.0).map_err(|e| failed(format!("{e:#}")))?;
        self.forget_old();
        let mut random = [0u8; 16];
        aws_lc_rs::rand::fill(&mut random).map_err(|_| failed("no random numbers".into()))?;
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        write_private(&self.0.join(&name), bytes).map_err(|e| failed(format!("{e:#}")))?;
        Ok(name)
    }

    /// The file a draft's `path` names, only ever one of these.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let ours = path.len() == 32 && path.bytes().all(|b| b.is_ascii_hexdigit());
        ours.then(|| fs::read(self.0.join(path)).ok()).flatten()
    }

    fn forget_old(&self) {
        let old = |path: &Path| {
            let changed = fs::metadata(path).and_then(|m| m.modified());
            changed.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > UPLOADS_KEPT))
        };
        for file in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if old(&file.path()) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

/// What a message starts as.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Start {
    New,
    Reply(i64),
    ReplyAll(i64),
    Forward(i64),
    /// One from Drafts.
    Draft(i64),
}

/// A send waiting for its time, or for the mail server to be reached.
#[derive(Debug, Serialize)]
pub struct Waiting {
    pub id: i64,
    pub account: i64,
    pub to: String,
    pub subject: String,
    pub snippet: String,
    /// When it goes (Unix ms).
    pub at: i64,
    /// It's to go later, as the user chose.
    pub later: bool,
    /// Why its last try failed.
    pub failed: Option<String>,
}

/// An email on its way out, or sent and not in the Sent folder yet.
#[derive(Debug, Serialize)]
pub struct Going {
    pub id: i64,
    pub text: String,
    pub at: i64,
    pub sent: bool,
    pub failed: Option<String>,
}

fn gone() -> Error {
    Error::Config("That email isn't here anymore.".into())
}

impl Server {
    /// The message to write: from `account`, or the one an answer is from. A
    /// forward says its original is from `date`.
    pub async fn start_writing(
        &self,
        start: Start,
        account: Option<i64>,
        date: &str,
    ) -> Result<Draft> {
        let (answer, original) = match start {
            Start::New => return self.new_message(account),
            Start::Draft(id) => return self.open_draft(id).await,
            Start::Reply(id) => (Answer::Reply, id),
            Start::ReplyAll(id) => (Answer::ReplyAll, id),
            Start::Forward(id) => (Answer::Forward, id),
        };
        // Older mail is stored without its body, and may lack its Cc.
        self.engine.fetch_body(original).await?;
        let store = self.engine.store();
        let (Some(m), Some(content)) = (store.message(original)?, store.content(original)?) else {
            return Err(gone());
        };
        let account = the_account(&store, m.account_id)?;
        let mut draft = Draft {
            account: account.id,
            ..Default::default()
        };
        answer.start(&mut draft, &m, &content, &account.email, date);
        let signed = if answer == Answer::Forward {
            store.signature_for(&account.email)?
        } else {
            signature::for_reply(&store, &account.email, original)?
        };
        draft.signature_id = signed.as_ref().map(|s| s.id);
        draft.signature = signed.map(|s| s.html);
        Ok(draft)
    }

    fn new_message(&self, account: Option<i64>) -> Result<Draft> {
        let store = self.engine.store();
        let accounts = store.accounts()?;
        let from = accounts
            .iter()
            .find(|a| Some(a.id) == account)
            .or_else(|| accounts.iter().find(|a| self.status(a.id).signed_in))
            .or(accounts.first())
            .ok_or_else(|| Error::Config("Your server has no mail accounts yet.".into()))?;
        let signed = store.signature_for(&from.email)?;
        Ok(Draft {
            account: from.id,
            signature_id: signed.as_ref().map(|s| s.id),
            signature: signed.map(|s| s.html),
            ..Default::default()
        })
    }

    /// A draft from Drafts, the files saved with it attached anew.
    async fn open_draft(&self, id: i64) -> Result<Draft> {
        let draft = self.engine.open_draft_whole(id).await?;
        let mut draft =
            draft.ok_or_else(|| Error::Config("That draft was sent or deleted.".into()))?;
        let mut saved = self.engine.store().draft_files(id)?.into_iter();
        for attachment in &mut draft.attachments {
            if let OutgoingAttachment::File { path, .. } = attachment
                && let Some(file) = saved.next()
            {
                *path = self.uploads.add(&file.data)?;
            }
        }
        // It may be another app's, and goes in the phone's own page.
        if let Some(html) = &mut draft.body_html {
            *html = signature::sanitize_template(&trackers::strip(html));
        }
        Ok(draft)
    }

    /// Copies of the files `draft` has from the phone, their true sizes
    /// noted in it.
    fn files_of(&self, draft: &mut Draft) -> Result<Vec<OutboxFile>> {
        let mut files = Vec::new();
        for attachment in &mut draft.attachments {
            let OutgoingAttachment::File { path, name, size } = attachment else {
                continue;
            };
            let data = self.uploads.read(path).ok_or_else(|| {
                Error::Config(format!("{name} is no longer here. Attach it again."))
            })?;
            *size = data.len() as u64;
            files.push(OutboxFile {
                name: name.clone(),
                mime: mime_for(name).into(),
                data,
            });
        }
        draft.check_size()?;
        Ok(files)
    }

    /// Queues `draft` to go out once the user can't undo it anymore, or at
    /// its Send Later time. `key` names the message: sent again, as when the
    /// phone missed the answer, it takes the first one's place. `None` if
    /// that one has gone out already.
    pub fn send(&self, mut draft: Draft, undo_ms: i64, key: &str) -> Result<Option<i64>> {
        write_text(&mut draft);
        for field in [&draft.to, &draft.cc, &draft.bcc] {
            draft::recipients(field)?;
        }
        if [&draft.to, &draft.cc, &draft.bcc]
            .iter()
            .all(|field| field.trim().is_empty())
        {
            return Err(Error::Config("Add at least one recipient.".into()));
        }
        let files = self.files_of(&mut draft)?;
        let mut keys = self.sent_keys.lock().unwrap();
        let mut store = self.engine.store();
        let account = the_account(&store, draft.account)?;
        if !self.status(account.id).signed_in {
            return Err(Error::Config(format!(
                "{} isn't signed in on your server.",
                account.label
            )));
        }
        let now = now_ms();
        draft.send_at = match &draft.send_later {
            Some(later) => later.at,
            None => now + undo_ms.clamp(0, UNDO_MAX_MS),
        };
        if let Some(at) = keys.iter().position(|(k, _)| k == key) {
            if !store.cancel_send(keys[at].1)? {
                return Ok(None);
            }
            keys.remove(at);
        }
        let json = serde_json::to_string(&draft).expect("drafts serialize");
        let id = match draft.draft_id {
            Some(saved) => send_saved(&mut store, saved, &draft, &json, &files)?,
            None => store.queue_send(account.id, &json, draft.send_at, &files)?,
        };
        if let Some(signature) = draft.signature_id.filter(|_| draft.signature.is_some()) {
            store.use_signature(&account.email, signature, now)?;
        }
        keys.push_front((key.to_owned(), id));
        keys.truncate(100);
        Ok(Some(id))
    }

    /// Takes a send back. False once it has gone out.
    pub fn undo_send(&self, id: i64) -> Result<bool> {
        let undone = self.engine.store().cancel_send(id)?;
        if undone {
            self.not_sent(id);
        }
        Ok(undone)
    }

    /// Moves a send that waits to Drafts.
    pub async fn take_back(&self, id: i64) -> Result<QueuedChange> {
        let change = self.engine.unschedule(id, false).await?;
        if matches!(change, QueuedChange::TakenBack { .. }) {
            self.not_sent(id);
        }
        Ok(change)
    }

    /// Send `id` left the outbox without going out, so its message can be
    /// sent anew.
    pub fn not_sent(&self, id: i64) {
        self.sent_keys
            .lock()
            .unwrap()
            .retain(|(_, sent)| *sent != id);
    }

    /// Keeps `draft` in Drafts, here and on its mail server. Returns the id
    /// it has there.
    pub fn save_draft(&self, mut draft: Draft) -> Result<i64> {
        write_text(&mut draft);
        let files = self.files_of(&mut draft)?;
        let files: Vec<DraftFile> = files.iter().map(DraftFile::Copy).collect();
        let mut store = self.engine.store();
        let account = the_account(&store, draft.account)?;
        let id = drafts::save(&mut store, &account, &draft, &files, now_ms())?;
        // Written on the phone, it isn't an Auto-Draft for the desktop app to tidy up.
        store.auto_draft_edited(id)?;
        drop(store);
        self.push_soon(account.id);
        Ok(id)
    }

    pub fn discard_draft(&self, id: i64) -> Result<()> {
        let mut store = self.engine.store();
        if store.draft_held(id)? {
            return Err(Error::Config("This draft is being sent.".into()));
        }
        let account = store.message(id)?.map(|m| m.account_id);
        store.discard_draft(id)?;
        drop(store);
        if let Some(account) = account {
            self.push_soon(account);
        }
        Ok(())
    }

    /// The sends waiting for their time or for a mail server, soonest first.
    pub fn waiting(&self) -> Result<Vec<Waiting>> {
        let waiting = self.engine.waiting_sends()?.into_iter().map(|send| {
            let to = [&send.draft.to, &send.draft.cc, &send.draft.bcc];
            let to: Vec<String> = to.iter().flat_map(|f| drafts::display_list(f)).collect();
            Waiting {
                id: send.id,
                account: send.account_id,
                to: to.join(", "),
                subject: send.draft.subject.trim().to_owned(),
                snippet: sending::snippet_of(&send.draft),
                at: send.send_at,
                later: send.draft.send_later.is_some(),
                failed: send.failed,
            }
        });
        Ok(waiting.collect())
    }

    /// What's on its way out in the conversation of email `id`.
    pub fn going(&self, id: i64) -> Result<Vec<Going>> {
        let mail = {
            let store = self.engine.store();
            let Some(m) = store.message(id)? else {
                return Ok(Vec::new());
            };
            let mut mail = self.engine.sending_mail(&store)?;
            mail.retain(|s| {
                s.stored.is_none()
                    && s.account_id == m.account_id
                    && s.conversation == Some(m.conversation)
            });
            mail
        };
        mail.into_iter()
            .map(|send| {
                let content = self.engine.sending_content(send.id)?;
                Ok(Going {
                    id: send.id,
                    text: content.map_or(send.snippet, |c| c.text),
                    at: send.at,
                    sent: send.sent,
                    failed: send.failed,
                })
            })
            .collect()
    }
}

fn the_account(store: &Store, id: i64) -> Result<Account> {
    store
        .account(id)?
        .ok_or_else(|| Error::Config("That account isn't on your server.".into()))
}

/// Writes the plain text that goes with the HTML the phone's editor makes.
fn write_text(draft: &mut Draft) {
    if let Some(html) = &draft.body_html {
        draft.body = signature::body_text(&signature::sanitize(html));
    }
}

/// Queues `draft`, which is in Drafts as `saved` and leaves it once it's out.
fn send_saved(
    store: &mut Store,
    saved: i64,
    draft: &Draft,
    json: &str,
    files: &[OutboxFile],
) -> Result<i64> {
    let held = || Error::Config("This draft is already on its way.".into());
    let gone = || Error::Config("This draft was already sent or deleted.".into());
    let reserved = match store.reserve_draft_send(saved)? {
        DraftSend::Reserved(reserved) => reserved,
        DraftSend::Held => return Err(held()),
        DraftSend::Gone => return Err(gone()),
    };
    match store.queue_draft_send(reserved, draft.account, json, draft.send_at, files)? {
        QueuedDraft::Queued(id) => Ok(id),
        QueuedDraft::Held => Err(held()),
        QueuedDraft::Gone => Err(gone()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use spark_mail::draft::SendLater;
    use spark_store::{AccountKind, Attachment, Incoming, NewAccount};

    use super::*;
    use crate::files::{Secrets, TestDir};
    use crate::mail::{self, List};

    /// A server with an account, signed in, and an email from Ana.
    fn start(dir: &TestDir) -> (Arc<Server>, i64) {
        let secrets = Arc::new(Secrets::open(&dir.0, &dir.0).unwrap());
        let server = Arc::new(Server::open(&dir.0, secrets).unwrap());
        let email = {
            let mut store = server.engine.store();
            let account = store
                .add_account(&NewAccount {
                    kind: AccountKind::Imap,
                    email: "me@example.com",
                    name: "Me",
                    label: "Work",
                    config: "{}",
                })
                .unwrap();
            store.add_signature("<div>Me</div>", "Me", 1).unwrap();
            let incoming = Incoming {
                account_id: account.id,
                mailbox: Some("INBOX".into()),
                uid: Some(1),
                message_id: Some("<1@x>".into()),
                from_name: "Ana".into(),
                from_address: "ana@example.com".into(),
                subject: "Lunch".into(),
                text: "At noon?".into(),
                attachments: vec![Attachment {
                    name: "menu.pdf".into(),
                    mime: "application/pdf".into(),
                    size: 9,
                    remote_id: None,
                }],
                ..Default::default()
            };
            store.add_incoming(&incoming, false).unwrap();
            server.tell_status(account.id, |status| status.signed_in = true);
            store.newest_message().unwrap()
        };
        (server, email)
    }

    fn queued(server: &Server, id: i64) -> Draft {
        let json = server.engine.store().outbox_draft(id).unwrap().unwrap();
        serde_json::from_str(&json).unwrap()
    }

    #[tokio::test]
    async fn a_reply_waits_to_be_undone_and_shows_in_its_conversation() {
        let dir = TestDir::new("reply");
        let (server, email) = start(&dir);
        let mut draft = server
            .start_writing(Start::Reply(email), None, "")
            .await
            .unwrap();
        assert_eq!(draft.to, "Ana <ana@example.com>");
        assert_eq!(draft.subject, "Re: Lunch");
        assert_eq!(draft.signature.as_deref(), Some("<div>Me</div>"));

        draft.body_html = Some("<div>Yes<script>x</script></div><ul><li>Soup</li></ul>".into());
        let before = now_ms();
        let id = server.send(draft.clone(), 10_000, "a").unwrap().unwrap();
        let sent = queued(&server, id);
        assert_eq!(sent.body, "Yes\n- Soup");
        assert!((before + 10_000..now_ms() + 10_001).contains(&sent.send_at));
        let going = server.going(email).unwrap();
        assert!(going[0].text.starts_with("Yes\n") && !going[0].sent);
        assert!(server.waiting().unwrap().is_empty(), "it goes any moment");

        // The phone missed the answer and sends it once more.
        let again = server.send(draft.clone(), 10_000, "a").unwrap().unwrap();
        assert_eq!(server.engine.store().outbox_sends().unwrap().len(), 1);
        assert!(server.undo_send(again).unwrap());
        assert!(!server.undo_send(again).unwrap(), "gone");
        assert!(server.going(email).unwrap().is_empty());

        // Taken back, it can be sent after all, but not once it's out.
        let id = server.send(draft.clone(), 0, "a").unwrap().unwrap();
        assert!(
            !server
                .engine
                .store()
                .claim_due_sends(1, i64::MAX)
                .unwrap()
                .is_empty()
        );
        assert!(!server.undo_send(id).unwrap());
        assert_eq!(server.send(draft.clone(), 0, "a").unwrap(), None);
        server.not_sent(id);
        assert!(server.send(draft, 0, "a").unwrap().is_some());
    }

    #[tokio::test]
    async fn mail_for_later_is_listed() {
        let dir = TestDir::new("later");
        let (server, _) = start(&dir);
        let mut draft = server.start_writing(Start::New, None, "").await.unwrap();
        assert_eq!(draft.signature_id, Some(1));
        let unsent = server.send(draft.clone(), 0, "a").unwrap_err();
        assert!(unsent.to_string().contains("recipient"));
        draft.to = "ana".into();
        assert!(server.send(draft.clone(), 0, "a").is_err());

        let at = now_ms() + 3_600_000;
        draft.to = "Ana <ana@example.com>, bo@example.com".into();
        draft.send_later = Some(SendLater {
            key: "custom".into(),
            at,
        });
        let id = server.send(draft, 5_000, "a").unwrap().unwrap();
        let waiting = server.waiting().unwrap();
        assert_eq!((waiting[0].id, waiting[0].at), (id, at));
        assert_eq!(waiting[0].to, "Ana <ana@example.com>, bo@example.com");
    }

    #[tokio::test]
    async fn a_draft_keeps_its_files() {
        let dir = TestDir::new("draft");
        let (server, email) = start(&dir);
        let mut draft = server
            .start_writing(Start::Forward(email), None, "Tuesday")
            .await
            .unwrap();
        assert!(draft.quote.as_ref().unwrap().contains("Date: Tuesday"));
        assert_eq!(draft.attachments.len(), 1, "the original's");
        draft.attachments.push(OutgoingAttachment::File {
            path: server.uploads.add(b"hello").unwrap(),
            name: "note.txt".into(),
            size: 1,
        });
        let saved = server.save_draft(draft.clone()).unwrap();

        // Listed at once, each on its own, and without a folder for them.
        let other = server.start_writing(Start::Reply(email), None, "").await;
        let other = server.save_draft(other.unwrap()).unwrap();
        {
            let store = server.engine.store();
            let (rows, _) = mail::list(&store, List::Drafts, None, 9).unwrap();
            let listed: Vec<i64> = rows.iter().map(|r| r.id).collect();
            assert_eq!(listed.len(), 2);
            assert!(listed.contains(&saved) && listed.contains(&other));
            let shown = mail::conversation(&store, email).unwrap().unwrap();
            assert!(shown.drafts.iter().any(|d| d.id == other));
        }

        let mut opened = server
            .start_writing(Start::Draft(saved), None, "")
            .await
            .unwrap();
        assert_eq!(opened.draft_id, Some(saved));
        assert!(matches!(
            &opened.attachments[..],
            [OutgoingAttachment::Message { .. }, OutgoingAttachment::File { path, size: 5, .. }]
                if server.uploads.read(path).unwrap() == b"hello"
        ));

        opened.to = "ana@example.com".into();
        let id = server.send(opened, 5_000, "a").unwrap().unwrap();
        let files = server.engine.store().outbox_files(id).unwrap();
        assert_eq!((files.len(), &files[0].data[..]), (1, &b"hello"[..]));
        assert!(server.discard_draft(saved).is_err(), "it's being sent");
        assert!(server.undo_send(id).unwrap());
        server.discard_draft(saved).unwrap();
        let gone = server.start_writing(Start::Draft(saved), None, "").await;
        assert!(gone.is_err());
    }

    #[tokio::test]
    async fn only_files_from_the_phone_can_be_attached() {
        let dir = TestDir::new("uploads");
        let (server, _) = start(&dir);
        let mut draft = server.start_writing(Start::New, None, "").await.unwrap();
        draft.to = "ana@example.com".into();
        let secret = dir.0.join("mail.sqlite");
        for path in [secret.to_str().unwrap(), "../mail.sqlite", ""] {
            draft.attachments = vec![OutgoingAttachment::File {
                path: path.into(),
                name: "x".into(),
                size: 1,
            }];
            let refused = server.send(draft.clone(), 0, "a").unwrap_err();
            assert!(refused.to_string().contains("no longer here"), "{path}");
        }
    }
}
