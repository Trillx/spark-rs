//! What a phone does about who mail is from: accepting and blocking senders,
//! which is the Gatekeeper, and leaving mailing lists.

use std::collections::HashSet;

use spark_mail::unsubscribe::Unsubscribed;
use spark_mail::{Error, Result};
use spark_store::{Change, Decision, MessageState, Screen, Store, now_ms};

use crate::sync::Server;

/// The senders waiting to be accepted, in `account` or any.
fn waiting(store: &Store, account: Option<i64>) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mail = store.inbox_conversations()?.into_iter();
    Ok(mail
        .filter(|m| m.screening && m.state == MessageState::Inbox)
        .filter(|m| account.is_none_or(|id| m.account_id == id))
        .map(|m| m.from_address)
        .filter(|address| seen.insert(address.to_lowercase()))
        .collect())
}

impl Server {
    /// Accepts, blocks or forgets senders and domains, for every account.
    /// Their mail follows, on the mail servers too (`Store::blocked_here`).
    /// Returns what undoes it.
    pub fn decide(&self, changes: &[Change]) -> Result<Vec<Change>> {
        let undo = self.engine.store().decide(changes, now_ms())?;
        self.push_all_soon();
        Ok(undo)
    }

    /// `decide` for everyone who waits in `account`, or in any.
    pub fn decide_all(&self, decision: Decision, account: Option<i64>) -> Result<Vec<Change>> {
        let waiting = waiting(&self.engine.store(), account)?;
        let changes: Vec<Change> = waiting
            .into_iter()
            .map(|address| Change {
                screen: Screen::Sender(address),
                decision: Some(decision),
            })
            .collect();
        self.decide(&changes)
    }

    /// Unsubscribes from the mailing list email `id` came from. The email a
    /// list may want goes out like any other; a page is for the user to open.
    pub async fn unsubscribe(&self, id: i64) -> Result<Unsubscribed> {
        let message = self.engine.store().message(id)?;
        let account = message.ok_or(Error::Gone)?.account_id;
        let result = self.engine.unsubscribe(id).await?;
        if let Some(draft) = result.draft(account) {
            let json = serde_json::to_string(&draft).expect("drafts serialize");
            let store = &mut self.engine.store();
            store.queue_send(account, &json, draft.send_at, &[])?;
        }
        Ok(result)
    }
}
