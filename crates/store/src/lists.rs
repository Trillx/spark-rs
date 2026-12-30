//! The lists beside the Inbox, by their newest conversations: for an app
//! that shows a page at a time rather than holding all the mail.

use rusqlite::params_from_iter;

use crate::{FolderRole, GatekeeperMode, LISTED, Message, MessageState, Result, Store, message_in};

/// Mail that's listed together, wherever it's kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailList {
    Pinned,
    State(MessageState),
    /// Every account's folder with this role. Drafts has each draft, also
    /// one saved here that its account has no folder for yet.
    Role(FolderRole),
    /// A stored folder.
    Folder(i64),
}

impl Store {
    /// The first `limit` conversations of `list`, each by its email that
    /// sorts first there: newest first, Snoozed by when it comes back
    /// (someday last), and Set Aside by when it went there. `account`
    /// leaves out the others'.
    pub fn listed(
        &self,
        list: MailList,
        account: Option<i64>,
        limit: usize,
    ) -> Result<Vec<Message>> {
        const LIVE: &str = "state NOT IN ('deleted', 'blocked')";
        const IN_FOLDER: &str = "id IN (SELECT message_id FROM folder_members WHERE folder_id";
        let mut values: Vec<i64> = vec![limit.try_into().unwrap_or(i64::MAX)];
        let (test, order) = match list {
            MailList::Pinned => {
                let screens = self.gatekeeper_mode()? == GatekeeperMode::BeforeInbox;
                let waiting = if screens { "AND screening = 0" } else { "" };
                (format!("pinned = 1 AND {LIVE} {waiting}"), "date")
            }
            MailList::State(state) => {
                let order = match state {
                    MessageState::Snoozed => "-COALESCE(snoozed_until, 1e15)",
                    MessageState::Aside => "COALESCE(aside_at, date)",
                    _ => "date",
                };
                (format!("state = '{}'", crate::state_str(state)), order)
            }
            MailList::Role(role) => {
                let saved = match role {
                    FolderRole::Drafts => "OR id IN (SELECT message_id FROM draft_uploads)",
                    _ => "",
                };
                let role = role.as_str();
                let folders = format!("IN (SELECT id FROM folders WHERE role = '{role}'))");
                (format!("{LIVE} AND ({IN_FOLDER} {folders} {saved})"), "date")
            }
            MailList::Folder(id) => {
                values.push(id);
                (format!("{LIVE} AND {IN_FOLDER} = ?2)"), "date")
            }
        };
        let together = match list {
            MailList::Role(FolderRole::Drafts) => "id",
            _ => "account_id, COALESCE(conversation, id)",
        };
        let account = account.map_or(String::new(), |id| {
            values.push(id);
            format!("AND account_id = ?{}", values.len())
        });
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT id, MAX({order}) AS first FROM messages
             WHERE {LISTED} AND {test} {account}
             GROUP BY {together}
             ORDER BY first DESC, id LIMIT ?1"
        ))?;
        let ids: Vec<i64> = stmt
            .query_map(params_from_iter(values), |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids.into_iter()
            .filter_map(|id| message_in(&self.conn, id).transpose())
            .collect()
    }
}
