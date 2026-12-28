//! Mail sent over SMTP, until its copy is in the account's Sent folder. Gmail
//! and some other servers put it there themselves; the sync engine does where
//! the server hasn't. Kept here meanwhile, so it survives a restart.

use rusqlite::{OptionalExtension, params};

use crate::{Result, Store};

/// Part of version 32.
pub(crate) const SCHEMA_SENT_COPIES: &str = "
CREATE TABLE sent_copies (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    -- With its angle brackets, to look for it on the server.
    message_id TEXT NOT NULL,
    raw BLOB NOT NULL,
    sent_at INTEGER NOT NULL
);
CREATE INDEX sent_copies_account ON sent_copies(account_id, sent_at);
";

/// An email that went out, to put in the Sent folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentCopy {
    pub id: i64,
    pub message_id: String,
    /// As sent, with its Bcc.
    pub raw: Vec<u8>,
    pub sent_at: i64,
}

impl Store {
    pub fn keep_sent_copy(
        &self,
        account_id: i64,
        message_id: &str,
        raw: &[u8],
        sent_at: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sent_copies (account_id, message_id, raw, sent_at) VALUES (?1, ?2, ?3, ?4)",
            params![account_id, message_id, raw, sent_at],
        )?;
        Ok(())
    }

    /// The account's copies of mail sent by `before`, oldest first.
    pub fn sent_copies(&self, account_id: i64, before: i64) -> Result<Vec<SentCopy>> {
        self.conn
            .prepare_cached(
                "SELECT id, message_id, raw, sent_at FROM sent_copies
                 WHERE account_id = ?1 AND sent_at <= ?2 ORDER BY sent_at",
            )?
            .query_map([account_id, before], |r| {
                Ok(SentCopy {
                    id: r.get(0)?,
                    message_id: r.get(1)?,
                    raw: r.get(2)?,
                    sent_at: r.get(3)?,
                })
            })?
            .collect()
    }

    /// The stored copy of an email sent from the account with `message_id`:
    /// the one in Sent if there are several, never a draft of it.
    pub fn sent_copy_of(&self, account_id: i64, message_id: &str) -> Result<Option<i64>> {
        self.conn
            .prepare_cached(
                "SELECT m.id FROM messages m
                 WHERE m.account_id = ?1 AND m.message_id = ?2
                   AND NOT EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                                   WHERE fm.message_id = m.id AND f.role = 'drafts')
                 ORDER BY EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                                  WHERE fm.message_id = m.id AND f.role = 'sent') DESC, m.date DESC
                 LIMIT 1",
            )?
            .query_row(params![account_id, message_id], |r| r.get(0))
            .optional()
    }

    /// Mail in the account's Sent folder with exactly this subject, stored
    /// after message `after`, oldest first: each one's id, Message-ID and
    /// snippet.
    pub fn sent_since(
        &self,
        account_id: i64,
        after: i64,
        subject: &str,
    ) -> Result<Vec<(i64, Option<String>, String)>> {
        self.conn
            .prepare_cached(
                "SELECT m.id, m.message_id, m.snippet FROM messages m
                 WHERE m.id > ?2 AND m.account_id = ?1 AND m.subject = ?3
                   AND EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                               WHERE fm.message_id = m.id AND f.role = 'sent')
                 ORDER BY m.id",
            )?
            .query_map(params![account_id, after, subject], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
    }

    /// The id of the newest stored message, or 0: one stored later has a
    /// higher id.
    pub fn newest_message(&self) -> Result<i64> {
        self.conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
                r.get(0)
            })
    }

    /// It's in the Sent folder, or never will be.
    pub fn drop_sent_copy(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM sent_copies WHERE id = ?1", [id])?;
        Ok(())
    }
}
