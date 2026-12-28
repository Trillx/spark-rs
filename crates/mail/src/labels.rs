//! Auto-Labels (see `spark_store::automation`) and the user's own labels
//! (`spark_store::labels`) on the server: a Gmail label over IMAP, or an
//! Outlook category on Microsoft 365, so the mail shows them in the
//! account's other apps too. Other IMAP servers have nothing like it; their
//! labels stay on this computer. The syncs in `imap` and `graph` read the
//! user's own back.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

use async_imap::types::Fetch;
use futures_util::TryStreamExt;
use spark_store::{LabelPush, Pending, Store};

use crate::graph::Graph;
use crate::imap::{self, Session, SyncState};
use crate::{Error, Result, utf7};

/// Most messages of a label change sent in one command.
const STORE_BATCH: usize = 500;
/// Most messages a round looks up or changes one at a time. The rest stay
/// queued for the next round, a moment later, so a label deleted off
/// thousands of emails doesn't hold up what else the account has to do.
const ONE_BY_ONE: usize = 100;

/// Sends account `account_id`'s queued labels to its Gmail server. Returns
/// how many messages changed. A message the server no longer has, or a
/// label it refuses, is dropped from the queue; the rest wait for the next
/// round if the connection fails.
///
/// Messages still where they were known to be are changed together, a
/// mailbox at a time. The others are looked for one by one.
pub async fn push_imap(
    session: &mut Session,
    store: &Mutex<Store>,
    state: &SyncState,
    account_id: i64,
) -> Result<usize> {
    let pushes = lock(store).label_pushes(account_id)?;
    if pushes.is_empty() {
        return Ok(0);
    }
    if !session.capabilities().await?.has_str("X-GM-EXT-1") {
        // Not Gmail: nowhere to put them.
        let store = lock(store);
        for push in &pushes {
            store.label_pushed(push)?;
        }
        return Ok(0);
    }
    // Labels go by the names the server has for them, whatever the case.
    let mut mailboxes = imap::mailboxes(session).await?;
    // Gmail makes a label it's asked to add, but not every version of it
    // has: one that's missing is made first.
    for push in pushes.iter().filter(|p| p.adding) {
        if let Entry::Vacant(missing) = mailboxes.entry(push.name.to_lowercase()) {
            let mailbox = utf7::encode(&push.name);
            match session.create(&mailbox).await {
                Ok(()) | Err(async_imap::error::Error::No(_)) => {}
                Err(e) => return Err(e.into()),
            }
            missing.insert(mailbox);
        }
    }
    let labels = Labels(mailboxes);
    let mut changed = push_together(session, store, state, &labels, &pushes).await?;

    let left = lock(store).label_pushes(account_id)?;
    for (message_id, mut pushes) in by_message(left).into_iter().take(ONE_BY_ONE) {
        // Additions first: taking a label off takes the message out of that
        // label's mailbox, which may be where it was found.
        pushes.sort_by_key(|p| !p.adding);
        let pending = lock(store).pending_for(message_id)?;
        let mut found = match &pending {
            Some(p) => imap::find(session, store, state, p).await?,
            None => None,
        };
        // Not where it was known to be (its label renamed or deleted in
        // another app, say): All Mail has it whatever its labels.
        if found.is_none()
            && let (Some(p), Some(all)) = (&pending, &state.archive)
        {
            found = imap::search(session, all, p).await?;
        }
        for push in &pushes {
            let Some((_, uid)) = found else {
                break;
            };
            let mut stored = store_label(session, &[uid], push, &labels).await?;
            if stored == Stored::Done(Vec::new()) {
                // Not at that UID any more: moved or relabeled elsewhere
                // since the last sync. All Mail has it whatever its labels.
                found = match (&pending, &state.archive) {
                    (Some(p), Some(all)) => imap::search(session, all, p).await?,
                    _ => None,
                };
                if let Some((_, uid)) = found {
                    stored = store_label(session, &[uid], push, &labels).await?;
                }
            }
            if matches!(&stored, Stored::Done(uids) if !uids.is_empty()) {
                changed.insert(message_id);
                went(&lock(store), push, &labels)?;
            }
        }
        // Done, refused, or the message is gone: off the queue.
        let store = lock(store);
        for push in &pushes {
            store.label_pushed(push)?;
        }
    }
    Ok(changed.len())
}

/// The labels' names on the server, by the user's in lower case.
struct Labels(HashMap<String, String>);

impl Labels {
    /// What the server calls label `name`.
    fn mailbox(&self, name: &str) -> String {
        match self.0.get(&name.to_lowercase()) {
            Some(mailbox) => mailbox.clone(),
            None => utf7::encode(name),
        }
    }
}

/// Sends the queued labels of the messages whose UIDs still stand, each
/// change of a label in one command for all of a mailbox's messages, and
/// takes what the server did off the queue. Returns the messages changed.
async fn push_together(
    session: &mut Session,
    store: &Mutex<Store>,
    state: &SyncState,
    labels: &Labels,
    pushes: &[LabelPush],
) -> Result<HashSet<i64>> {
    // Where each message is, by mailbox.
    let mut places: BTreeMap<String, Vec<(Pending, u32)>> = BTreeMap::new();
    {
        let store = lock(store);
        let ids: BTreeSet<i64> = pushes.iter().map(|p| p.message_id).collect();
        for id in ids {
            if let Some(p) = store.pending_for(id)?
                && let (Some(mailbox), Some(uid)) = (p.mailbox.clone(), p.uid)
            {
                places.entry(mailbox).or_default().push((p, uid));
            }
        }
    }
    let mut changed = HashSet::new();
    for (mailbox, messages) in places {
        let selected = match session.select(&mailbox).await {
            Ok(selected) => selected,
            // Renamed or deleted elsewhere.
            Err(async_imap::error::Error::No(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        // They're all in the same mailbox, so one tells for all of them.
        let (first, _) = &messages[0];
        if !imap::uid_is_current(store, state, first, &mailbox, selected.uid_validity)? {
            continue;
        }
        let uids: HashMap<i64, u32> = messages.iter().map(|(p, uid)| (p.id, *uid)).collect();
        // Each change, with the messages it's for. Additions first, and the
        // label whose mailbox this is last: without it they're not here.
        type Change<'a> = (bool, bool, &'a str);
        let mut changes: BTreeMap<Change<'_>, Vec<(u32, &LabelPush)>> = BTreeMap::new();
        for push in pushes {
            if let Some(uid) = uids.get(&push.message_id) {
                let here = labels.mailbox(&push.name) == mailbox;
                changes
                    .entry((!push.adding, here, push.name.as_str()))
                    .or_default()
                    .push((*uid, push));
            }
        }
        for messages in changes.values() {
            for batch in messages.chunks(STORE_BATCH) {
                let uids: Vec<u32> = batch.iter().map(|(uid, _)| *uid).collect();
                let Stored::Done(done) = store_label(session, &uids, batch[0].1, labels).await?
                else {
                    // For one of them, maybe: each is tried by itself.
                    continue;
                };
                let store = lock(store);
                for (_, push) in batch.iter().filter(|(uid, _)| done.contains(uid)) {
                    went(&store, push, labels)?;
                    store.label_pushed(push)?;
                    changed.insert(push.message_id);
                }
            }
        }
    }
    Ok(changed)
}

/// The server did `push`. A label taken off takes the message out of the
/// label's mailbox.
fn went(store: &Store, push: &LabelPush, labels: &Labels) -> Result<()> {
    if !push.adding {
        store.left_mailbox(push.message_id, &labels.mailbox(&push.name))?;
    }
    Ok(())
}

/// How a label went on or off messages.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stored {
    /// The UIDs of those the server changed. Nothing in the selected
    /// mailbox has the others' now.
    Done(Vec<u32>),
    /// It won't take it next time either.
    Refused,
}

/// Puts `push`'s label on messages `uids` of the selected mailbox, or takes
/// it off. The answer lists the messages it changed.
async fn store_label(
    session: &mut Session,
    uids: &[u32],
    push: &LabelPush,
    labels: &Labels,
) -> Result<Stored> {
    let op = if push.adding { "+" } else { "-" };
    let label = quoted(&labels.mailbox(&push.name));
    let item = format!("{op}X-GM-LABELS ({label})");
    let stored: async_imap::error::Result<Vec<Fetch>> = async {
        session
            .uid_store(imap::uid_set(uids), item)
            .await?
            .try_collect()
            .await
    }
    .await;
    match stored {
        Ok(fetched) => Ok(Stored::Done(
            fetched
                .iter()
                .filter_map(|f| f.uid)
                .filter(|uid| uids.contains(uid))
                .collect(),
        )),
        Err(async_imap::error::Error::No(e)) => {
            eprintln!("spark-rs: Gmail refused the label {}: {e}", push.name);
            Ok(Stored::Refused)
        }
        Err(e) => Err(e.into()),
    }
}

/// Sends account `account_id`'s queued labels to Microsoft 365 as Outlook
/// categories, keeping the categories the message had. Returns how many
/// messages changed. A round does `ONE_BY_ONE` messages at most; the rest
/// wait for the next one, a moment later.
pub async fn push_graph(graph: &Graph, store: &Mutex<Store>, account_id: i64) -> Result<usize> {
    let pushes = lock(store).label_pushes(account_id)?;
    let mut changed = 0;
    for (message_id, pushes) in by_message(pushes).into_iter().take(ONE_BY_ONE) {
        let remote = lock(store)
            .pending_for(message_id)?
            .and_then(|p| p.remote_id);
        if let Some(remote) = remote {
            match set_categories(graph, &remote, &pushes).await {
                Ok(Some(true)) => changed += 1,
                Ok(Some(false)) | Err(Error::Gone) => {}
                // Changed under it every time: the next round tries again.
                Ok(None) => continue,
                Err(e) => return Err(e),
            }
        }
        let store = lock(store);
        for push in &pushes {
            store.label_pushed(push)?;
        }
    }
    Ok(changed)
}

/// Times a message's categories are read again when another app changed
/// them between the read and the write.
const CATEGORY_TRIES: usize = 3;

/// Applies `pushes` to message `remote`'s categories without losing one
/// another app adds meanwhile. Returns whether they changed, or `None` if
/// the message kept changing under it.
async fn set_categories(graph: &Graph, remote: &str, pushes: &[LabelPush]) -> Result<Option<bool>> {
    for _ in 0..CATEGORY_TRIES {
        let (had, version) = graph.categories(remote).await?;
        let wanted = categorized(&had, pushes);
        if wanted == had {
            return Ok(Some(false));
        }
        if graph
            .set_categories(remote, &wanted, version.as_deref())
            .await?
        {
            return Ok(Some(true));
        }
    }
    Ok(None)
}

/// The pushes of each message, in the order they were queued.
fn by_message(pushes: Vec<LabelPush>) -> BTreeMap<i64, Vec<LabelPush>> {
    let mut grouped: BTreeMap<i64, Vec<LabelPush>> = BTreeMap::new();
    for push in pushes {
        grouped.entry(push.message_id).or_default().push(push);
    }
    grouped
}

/// A message's categories `had`, with `pushes` added and taken off.
fn categorized(had: &[String], pushes: &[LabelPush]) -> Vec<String> {
    let mut categories = had.to_vec();
    for push in pushes {
        let present = categories
            .iter()
            .position(|c| c.to_lowercase() == push.name.to_lowercase());
        match (push.adding, present) {
            (true, None) => categories.push(push.name.clone()),
            (false, Some(i)) => {
                categories.remove(i);
            }
            _ => {}
        }
    }
    categories
}

/// An IMAP quoted string.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn lock(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push(message_id: i64, name: &str, adding: bool) -> LabelPush {
        LabelPush {
            message_id,
            name: name.into(),
            adding,
        }
    }

    #[test]
    fn categories_keep_the_users_own() {
        let had = vec!["Red category".to_owned(), "To respond".to_owned()];
        let pushes = [push(1, "to respond", false), push(1, "Actioned", true)];
        assert_eq!(categorized(&had, &pushes), ["Red category", "Actioned"]);
        // Already there, or already gone: nothing changes.
        let pushes = [push(1, "Red category", true), push(1, "FYI", false)];
        assert_eq!(categorized(&had, &pushes), had);
    }

    #[test]
    fn groups_pushes_by_message() {
        let grouped = by_message(vec![
            push(2, "FYI", true),
            push(1, "News", true),
            push(2, "To respond", false),
        ]);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[&2].len(), 2);
        assert_eq!(grouped[&2][1].name, "To respond");
    }

    #[tokio::test]
    async fn outlook_categories_follow_the_label() {
        use crate::graph::tests::{Answer, serve};
        use serde_json::json;
        use spark_store::{AccountKind, AutoLabel, Incoming, NewAccount};

        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Microsoft,
                email: "me@contoso.com",
                name: "Me",
                label: "Work",
                config: "{}",
            })
            .unwrap();
        let mut ids = Vec::new();
        for remote in ["AAMk1", "AAMk2"] {
            let added = store
                .add_incoming(
                    &Incoming {
                        account_id: account.id,
                        remote_id: Some(remote.into()),
                        from_address: "dana@contoso.com".into(),
                        subject: "Budget".into(),
                        ..Default::default()
                    },
                    false,
                )
                .unwrap();
            let spark_store::Added::New(id) = added else {
                panic!("new");
            };
            ids.push(id);
        }
        store
            .set_auto_label(ids[0], Some(AutoLabel::ToRespond), true)
            .unwrap();
        // The second is gone from the server by now.
        store
            .set_auto_label(ids[1], Some(AutoLabel::News), true)
            .unwrap();
        let (base, seen) = serve(
            |asked, _| match (asked.method.as_str(), asked.path.as_str()) {
                ("GET", "/me/messages/AAMk1?$select=categories") => Answer::json(
                    json!({ "categories": ["Blue category"], "@odata.etag": "W/\"v1\"" }),
                ),
                ("PATCH", "/me/messages/AAMk1") => Answer::json(json!({})),
                _ => Answer::status(404),
            },
        )
        .await;
        let graph = Graph::with_base(&base, "token");
        let store = Mutex::new(store);
        assert_eq!(push_graph(&graph, &store, account.id).await.unwrap(), 1);
        let asked = seen.take();
        let patch = asked.iter().find(|a| a.method == "PATCH").unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&patch.body).unwrap(),
            json!({ "categories": ["Blue category", "To respond"] })
        );
        assert_eq!(patch.if_match.as_deref(), Some("W/\"v1\""));
        assert!(!store.lock().unwrap().has_label_work(account.id).unwrap());
    }

    #[tokio::test]
    async fn a_category_added_in_outlook_meanwhile_is_kept() {
        use crate::graph::tests::{Answer, serve};
        use serde_json::json;
        use spark_store::{AccountKind, AutoLabel};

        let (mut store, account, id) = one_email(AccountKind::Microsoft);
        store
            .set_auto_label(id, Some(AutoLabel::News), true)
            .unwrap();
        // The user adds a category in Outlook between the read and the write.
        let (base, seen) = serve(|asked, attempt| match (asked.method.as_str(), attempt) {
            ("GET", 0) => Answer::json(json!({ "categories": ["Existing"], "@odata.etag": "v1" })),
            ("PATCH", 0) => Answer::status(412),
            ("GET", _) => {
                Answer::json(json!({ "categories": ["Existing", "Mine"], "@odata.etag": "v2" }))
            }
            ("PATCH", _) if asked.if_match.as_deref() == Some("v2") => Answer::json(json!({})),
            _ => Answer::status(412),
        })
        .await;
        let graph = Graph::with_base(&base, "token");
        let store = Mutex::new(store);
        assert_eq!(push_graph(&graph, &store, account).await.unwrap(), 1);
        let patches: Vec<_> = seen
            .take()
            .into_iter()
            .filter(|a| a.method == "PATCH")
            .collect();
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[0].if_match.as_deref(), Some("v1"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&patches[1].body).unwrap(),
            json!({ "categories": ["Existing", "Mine", "News"] })
        );
        assert!(!store.lock().unwrap().has_label_work(account).unwrap());
    }

    #[tokio::test]
    async fn a_message_that_keeps_changing_waits_for_the_next_round() {
        use crate::graph::tests::{Answer, serve};
        use serde_json::json;
        use spark_store::{AccountKind, AutoLabel};

        let (mut store, account, id) = one_email(AccountKind::Microsoft);
        store
            .set_auto_label(id, Some(AutoLabel::News), true)
            .unwrap();
        let (base, _) = serve(|asked, _| match asked.method.as_str() {
            "GET" => Answer::json(json!({ "categories": [], "@odata.etag": "v1" })),
            _ => Answer::status(412),
        })
        .await;
        let graph = Graph::with_base(&base, "token");
        let store = Mutex::new(store);
        assert_eq!(push_graph(&graph, &store, account).await.unwrap(), 0);
        assert!(store.lock().unwrap().has_label_work(account).unwrap());
    }

    /// An account of `kind` with one inbox email, UID 10, `<1@example.com>`.
    fn one_email(kind: spark_store::AccountKind) -> (Store, i64, i64) {
        email_in(kind, "INBOX", 10)
    }

    /// `one_email`, known to be at `uid` in `mailbox`.
    fn email_in(kind: spark_store::AccountKind, mailbox: &str, uid: u32) -> (Store, i64, i64) {
        use spark_store::{Added, Incoming, NewAccount};
        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind,
                email: "me@example.com",
                name: "Me",
                label: "Me",
                config: "{}",
            })
            .unwrap();
        let Added::New(id) = store
            .add_incoming(
                &Incoming {
                    account_id: account.id,
                    remote_id: Some("AAMk1".into()),
                    mailbox: Some(mailbox.into()),
                    uid: Some(uid),
                    message_id: Some("<1@example.com>".into()),
                    from_address: "dana@example.com".into(),
                    subject: "Budget".into(),
                    ..Default::default()
                },
                false,
            )
            .unwrap()
        else {
            panic!("new");
        };
        (store, account.id, id)
    }

    /// A scripted Gmail: `reply` gives the untagged lines for each command
    /// (without its tag), and every command then gets OK. Returns a session
    /// on it, and the commands it saw once the session is dropped.
    async fn scripted_gmail(
        reply: impl Fn(&str) -> String + Send + 'static,
    ) -> (Session, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut io = BufReader::new(stream);
            io.get_mut()
                .write_all(b"* OK Gimap ready\r\n")
                .await
                .unwrap();
            let mut commands = Vec::new();
            loop {
                let mut line = String::new();
                if io.read_line(&mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                commands.push(command.to_owned());
                let untagged = if command == "CAPABILITY" {
                    "* CAPABILITY IMAP4rev1 UIDPLUS MOVE X-GM-EXT-1\r\n".to_owned()
                } else {
                    reply(command)
                };
                // "NO" refuses the command.
                let answer = if untagged == "NO" {
                    format!("{tag} NO [NONEXISTENT] no such mailbox\r\n")
                } else {
                    format!("{untagged}{tag} OK done\r\n")
                };
                if io.get_mut().write_all(answer.as_bytes()).await.is_err() {
                    break;
                }
            }
            commands
        });
        let server_at = imap::Server {
            host: "127.0.0.1".into(),
            port,
            security: imap::Security::Plain,
            trusted_cert: None,
        };
        (imap::login(&server_at, "me", "pw").await.unwrap(), server)
    }

    /// Answers SELECT with UIDVALIDITY 1, and LIST with the labels there are.
    fn gmail_basics(command: &str) -> Option<String> {
        if command.starts_with("SELECT ") {
            Some("* 1 EXISTS\r\n* OK [UIDVALIDITY 1] UIDs valid\r\n".into())
        } else if command.starts_with("LIST ") {
            Some("* LIST (\\HasNoChildren) \"/\" \"News\"\r\n* LIST (\\HasNoChildren) \"/\" \"FYI\"\r\n* LIST (\\HasNoChildren) \"/\" \"To respond\"\r\n".into())
        } else {
            None
        }
    }

    #[tokio::test]
    async fn a_gmail_message_moved_meanwhile_is_found_in_all_mail() {
        use spark_store::{AccountKind, AutoLabel};
        let (mut store, account, id) = one_email(AccountKind::Gmail);
        store
            .set_auto_label(id, Some(AutoLabel::News), true)
            .unwrap();
        let store = Mutex::new(store);
        // Archived in another app: INBOX's UID 10 is gone, All Mail has it as 77.
        let (mut session, server) = scripted_gmail(|command| {
            if let Some(basic) = gmail_basics(command) {
                return basic;
            }
            if command.starts_with("UID STORE 77 ") {
                "* 5 FETCH (UID 77 X-GM-LABELS (News))\r\n".into()
            } else if command.starts_with("UID SEARCH ") {
                "* SEARCH 77\r\n".into()
            } else if command.starts_with("UID FETCH 77 ") {
                let header = "Message-ID: <1@example.com>\r\n\r\n";
                format!(
                    "* 5 FETCH (UID 77 BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{header})\r\n",
                    header.len()
                )
            } else {
                // UID STORE 10: nothing has that UID now, so nothing changes.
                String::new()
            }
        })
        .await;
        let state = SyncState {
            uid_validity: Some(1),
            archive: Some("[Gmail]/All Mail".into()),
            ..Default::default()
        };
        assert_eq!(
            push_imap(&mut session, &store, &state, account)
                .await
                .unwrap(),
            1
        );
        assert!(!store.lock().unwrap().has_label_work(account).unwrap());
        drop(session);
        let commands = server.await.unwrap();
        assert!(
            commands
                .iter()
                .any(|c| c.starts_with("UID STORE 10 +X-GM-LABELS"))
        );
        assert!(commands.iter().any(|c| c == "SELECT \"[Gmail]/All Mail\""));
        assert!(
            commands
                .iter()
                .any(|c| c.starts_with("UID STORE 77 +X-GM-LABELS (\"News\")"))
        );
    }

    #[tokio::test]
    async fn a_gmail_message_not_where_it_was_is_found_in_all_mail() {
        use spark_store::{AccountKind, AutoLabel};
        // Known only in a label's mailbox, which was deleted in Gmail since.
        let (mut store, account, id) = email_in(AccountKind::Gmail, "Old label", 5);
        store
            .set_auto_label(id, Some(AutoLabel::News), true)
            .unwrap();
        let store = Mutex::new(store);
        let selected = std::sync::Mutex::new(String::new());
        let (mut session, server) = scripted_gmail(move |command| {
            if let Some(mailbox) = command.strip_prefix("SELECT ") {
                if mailbox == "\"Old label\"" {
                    return "NO".into();
                }
                *selected.lock().unwrap() = mailbox.to_owned();
            }
            if let Some(basic) = gmail_basics(command) {
                return basic;
            }
            let in_all_mail = *selected.lock().unwrap() == "\"[Gmail]/All Mail\"";
            if command.starts_with("UID SEARCH ") {
                if in_all_mail {
                    "* SEARCH 77\r\n".into()
                } else {
                    "* SEARCH\r\n".into()
                }
            } else if command.starts_with("UID FETCH 77 ") {
                let header = "Message-ID: <1@example.com>\r\n\r\n";
                format!(
                    "* 5 FETCH (UID 77 BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{header})\r\n",
                    header.len()
                )
            } else if command.starts_with("UID STORE 77 ") {
                "* 5 FETCH (UID 77 X-GM-LABELS (News))\r\n".into()
            } else {
                String::new()
            }
        })
        .await;
        let state = SyncState {
            uid_validity: Some(1),
            archive: Some("[Gmail]/All Mail".into()),
            ..Default::default()
        };
        assert_eq!(
            push_imap(&mut session, &store, &state, account)
                .await
                .unwrap(),
            1
        );
        assert!(!store.lock().unwrap().has_label_work(account).unwrap());
        drop(session);
        let commands = server.await.unwrap();
        assert!(
            commands
                .iter()
                .any(|c| c.starts_with("UID STORE 77 +X-GM-LABELS (\"News\")"))
        );
    }

    #[tokio::test]
    async fn a_new_gmail_label_goes_on_before_the_old_one_comes_off() {
        use spark_store::{AccountKind, AutoLabel};
        let (mut store, account, id) = one_email(AccountKind::Gmail);
        store
            .set_auto_label(id, Some(AutoLabel::ToRespond), true)
            .unwrap();
        for push in store.label_pushes(account).unwrap() {
            store.label_pushed(&push).unwrap();
        }
        store
            .set_auto_label(id, Some(AutoLabel::Fyi), true)
            .unwrap();
        let store = Mutex::new(store);
        let (mut session, server) = scripted_gmail(|command| {
            if let Some(basic) = gmail_basics(command) {
                return basic;
            }
            if command.starts_with("UID STORE 10 ") {
                "* 1 FETCH (UID 10 X-GM-LABELS (FYI))\r\n".into()
            } else {
                String::new()
            }
        })
        .await;
        let state = SyncState {
            uid_validity: Some(1),
            ..Default::default()
        };
        assert_eq!(
            push_imap(&mut session, &store, &state, account)
                .await
                .unwrap(),
            1
        );
        drop(session);
        let stores: Vec<String> = server
            .await
            .unwrap()
            .into_iter()
            .filter(|c| c.starts_with("UID STORE"))
            .collect();
        assert_eq!(
            stores,
            [
                "UID STORE 10 +X-GM-LABELS (\"FYI\")",
                "UID STORE 10 -X-GM-LABELS (\"To respond\")"
            ]
        );
    }

    /// A store with a Gmail account, `count` inbox emails (UIDs from 1) and
    /// the user's label `name`: the account's, the emails' and its id.
    fn labeled(count: u32, name: &str) -> (Store, i64, Vec<i64>, i64) {
        let (mut store, account, _) = email_in(spark_store::AccountKind::Gmail, INBOX, count + 1);
        let ids = (1..=count)
            .map(|uid| {
                let m = spark_store::Incoming {
                    account_id: account,
                    mailbox: Some(INBOX.into()),
                    uid: Some(uid),
                    message_id: Some(format!("n{uid}@example.com")),
                    ..Default::default()
                };
                let added = store.add_incoming(&m, false).unwrap();
                let (spark_store::Added::New(id) | spark_store::Added::Known(id)) = added;
                id
            })
            .collect();
        let label = store.save_label(None, &draft(name), 1).unwrap().label.id;
        (store, account, ids, label)
    }

    const INBOX: &str = "INBOX";

    fn draft(name: &str) -> spark_store::LabelDraft {
        spark_store::LabelDraft {
            name: name.into(),
            color: "#3366ff".into(),
            description: String::new(),
            ai: false,
        }
    }

    /// The STORE commands a scripted Gmail saw, and those making mailboxes.
    async fn changes(server: tokio::task::JoinHandle<Vec<String>>) -> Vec<String> {
        server
            .await
            .unwrap()
            .into_iter()
            .filter(|c| c.starts_with("UID STORE") || c.starts_with("CREATE"))
            .collect()
    }

    /// Answers `UID STORE` as having changed all the messages it names.
    fn stores_all(command: &str) -> String {
        let Some(rest) = command.strip_prefix("UID STORE ") else {
            return String::new();
        };
        let (set, _) = rest.split_once(' ').unwrap();
        set.split(',')
            .flat_map(|part| {
                let (a, b) = part.split_once(':').unwrap_or((part, part));
                a.parse::<u32>().unwrap()..=b.parse::<u32>().unwrap()
            })
            .map(|uid| format!("* {uid} FETCH (UID {uid} X-GM-LABELS ())\r\n"))
            .collect()
    }

    fn at_inbox() -> SyncState {
        SyncState {
            uid_validity: Some(1),
            archive: Some("[Gmail]/All Mail".into()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_label_renamed_on_many_emails_goes_to_gmail_in_a_few_commands() {
        let (mut store, account, ids, label) = labeled(1200, "Kunden");
        store.set_label(&ids, label, true).unwrap();
        for push in store.label_pushes(account).unwrap() {
            store.label_pushed(&push).unwrap();
        }
        store.save_label(Some(label), &draft("Müller"), 2).unwrap();
        let store = Mutex::new(store);
        let (mut session, server) = scripted_gmail(|command| {
            if command.starts_with("LIST ") {
                // Its own spelling is what it's called there.
                "* LIST (\\HasNoChildren) \"/\" \"KUNDEN\"\r\n".into()
            } else if let Some(basic) = gmail_basics(command) {
                basic
            } else {
                stores_all(command)
            }
        })
        .await;
        let pushed = push_imap(&mut session, &store, &at_inbox(), account).await;
        assert_eq!(pushed.unwrap(), 1200);
        assert!(!store.lock().unwrap().has_label_work(account).unwrap());
        drop(session);
        assert_eq!(
            changes(server).await,
            [
                "CREATE \"M&APw-ller\"",
                "UID STORE 1:500 +X-GM-LABELS (\"M&APw-ller\")",
                "UID STORE 501:1000 +X-GM-LABELS (\"M&APw-ller\")",
                "UID STORE 1001:1200 +X-GM-LABELS (\"M&APw-ller\")",
                "UID STORE 1:500 -X-GM-LABELS (\"KUNDEN\")",
                "UID STORE 501:1000 -X-GM-LABELS (\"KUNDEN\")",
                "UID STORE 1001:1200 -X-GM-LABELS (\"KUNDEN\")",
            ]
        );
    }

    #[tokio::test]
    async fn emails_to_look_for_one_by_one_dont_take_all_of_a_round() {
        let count = ONE_BY_ONE as u32 + 20;
        let (mut store, account, ids, label) = labeled(count, "Trips");
        store.set_label(&ids, label, true).unwrap();
        let store = Mutex::new(store);
        // None is where it was, nor anywhere else.
        let (mut session, _server) =
            scripted_gmail(|command| gmail_basics(command).unwrap_or_default()).await;
        let pushed = push_imap(&mut session, &store, &at_inbox(), account).await;
        assert_eq!(pushed.unwrap(), 0);
        let left = |store: &Mutex<Store>| store.lock().unwrap().label_pushes(account).unwrap();
        assert_eq!(left(&store).len(), 20, "for the next round");
        push_imap(&mut session, &store, &at_inbox(), account)
            .await
            .unwrap();
        assert!(left(&store).is_empty());
    }

    /// An archived email known from the mailbox of the user's Gmail label
    /// Clients, UID 7: the store, and the account's, the email's and the
    /// label's ids.
    fn in_label_mailbox() -> (Store, i64, i64, i64) {
        let (mut store, account, _, label) = labeled(1, "Clients");
        store
            .replace_folders(
                account,
                &[spark_store::RemoteFolder {
                    remote_id: "Clients".into(),
                    parent: None,
                    name: "Clients".into(),
                    role: None,
                    selectable: true,
                }],
            )
            .unwrap();
        let folder = store.folders().unwrap().remove(0);
        store
            .set_folder_synced(folder.id, r#"{"uidValidity":1}"#, 1)
            .unwrap();
        let m = spark_store::Incoming {
            account_id: account,
            mailbox: Some("Clients".into()),
            uid: Some(7),
            message_id: Some("archived@example.com".into()),
            unread: true,
            labels: Some(vec!["Clients".into()]),
            ..Default::default()
        };
        let added = store.add_folder_message(folder.id, &m).unwrap();
        let (spark_store::Added::New(id) | spark_store::Added::Known(id)) = added;
        (store, account, id, label)
    }

    #[tokio::test]
    async fn an_email_known_from_a_labels_mailbox_leaves_it_with_the_label() {
        let (mut store, account, id, label) = in_label_mailbox();
        let trips = store.save_label(None, &draft("Trips"), 1).unwrap();
        let trips = trips.label.id;
        store.set_label(&[id], trips, true).unwrap();
        for push in store.label_pushes(account).unwrap() {
            store.label_pushed(&push).unwrap();
        }
        let read = spark_store::Patch {
            unread: Some(false),
            ..Default::default()
        };
        store.update(id, &read, 1).unwrap();
        store.set_label(&[id], label, false).unwrap();
        store.set_label(&[id], trips, false).unwrap();
        let mut pending = store.pending(account, i64::MAX, 0).unwrap();
        assert_eq!(pending.len(), 1);
        let store = Mutex::new(store);
        let (mut session, server) =
            scripted_gmail(|command| gmail_basics(command).unwrap_or_else(|| stores_all(command)))
                .await;
        // Marked read where it is: archived already, it isn't moved.
        let mut state = at_inbox();
        imap::push(
            &mut session,
            &store,
            &mut state,
            std::mem::take(&mut pending),
        )
        .await
        .unwrap();
        push_imap(&mut session, &store, &state, account)
            .await
            .unwrap();
        let at = store.lock().unwrap().pending_for(id).unwrap().unwrap();
        assert_eq!((at.mailbox, at.uid), (None, None), "not there any more");
        drop(session);
        let commands = server.await.unwrap();
        assert!(
            !commands
                .iter()
                .any(|c| c.contains("MOVE") || c.contains("COPY")),
            "{commands:?}"
        );
        let stores: Vec<&String> = commands
            .iter()
            .filter(|c| c.starts_with("UID STORE"))
            .collect();
        // The label it's found by comes off last.
        assert_eq!(
            stores,
            [
                "UID STORE 7 +FLAGS.SILENT (\\Seen)",
                "UID STORE 7 -X-GM-LABELS (\"Trips\")",
                "UID STORE 7 -X-GM-LABELS (\"Clients\")",
            ]
        );
    }

    #[tokio::test]
    async fn archived_mail_back_to_the_inbox_keeps_its_label() {
        let (mut store, account, id, _) = in_label_mailbox();
        let back = spark_store::Patch {
            state: Some(spark_store::MessageState::Inbox),
            ..Default::default()
        };
        store.update(id, &back, 1).unwrap();
        let pending = store.pending(account, i64::MAX, 0).unwrap();
        let store = Mutex::new(store);
        let (mut session, server) =
            scripted_gmail(|command| gmail_basics(command).unwrap_or_default()).await;
        imap::push(&mut session, &store, &mut at_inbox(), pending)
            .await
            .unwrap();
        drop(session);
        let commands = server.await.unwrap();
        // A MOVE would take the label off.
        assert!(
            commands.iter().any(|c| c == "UID COPY 7 \"INBOX\""),
            "{commands:?}"
        );
        assert!(!commands.iter().any(|c| c.contains("MOVE")));
    }

    #[test]
    fn quotes_label_names() {
        assert_eq!(quoted("To respond"), "\"To respond\"");
        assert_eq!(quoted(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
