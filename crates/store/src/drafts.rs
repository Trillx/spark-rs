//! Drafts the composer saves. A draft is a message row in the account's
//! Drafts folder, so it lists at once; what's saved waits in `draft_uploads`
//! until the sync engine puts it on the server, replacing the copy the draft
//! had there. Server copies that were replaced, discarded or sent wait in
//! `draft_removals` to be deleted. Both survive restarts and being offline.

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, Ordering};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Attachment, Category, Incoming, MessageState, OutboxFile, Place, Result, Store,
    attachments_from_json, insert_message, json, queue_send_in,
};

/// Version 5: the draft queue; Bcc of stored mail (drafts keep theirs); and
/// the draft a queued send came from, which isn't listed while it waits.
pub(crate) const SCHEMA_DRAFTS: &str = "
CREATE TABLE draft_uploads (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    draft TEXT NOT NULL,
    saved_at INTEGER NOT NULL
);

CREATE TABLE draft_files (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES draft_uploads(message_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    mime TEXT NOT NULL,
    data BLOB NOT NULL
);
CREATE INDEX draft_files_message ON draft_files(message_id, position);

CREATE TABLE draft_removals (
    id INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    mailbox TEXT,
    uid INTEGER,
    remote_id TEXT,
    message_id TEXT
);

ALTER TABLE messages ADD COLUMN bcc_list TEXT NOT NULL DEFAULT '[]';
ALTER TABLE outbox ADD COLUMN draft_message INTEGER REFERENCES messages(id) ON DELETE SET NULL;
";

/// Drafts reserved for a send from the composer (`Store::reserve_draft_send`).
/// Temporary, made each time the store opens like `changes::WATCH_MESSAGES`,
/// so a reservation lasts this opening of the store at most. One ends with
/// its draft's row, however that's deleted: a new draft given the same id
/// isn't reserved.
pub(crate) const WATCH_SENDS: &str = "
CREATE TEMP TABLE draft_sends (draft INTEGER PRIMARY KEY, token INTEGER NOT NULL);
CREATE TEMP TRIGGER draft_send_ended AFTER DELETE ON main.messages BEGIN
    DELETE FROM draft_sends WHERE draft = OLD.id;
END;
";

/// What the composer saved, for the draft's message row.
pub struct DraftSave<'a> {
    pub account_id: i64,
    /// The composer's draft, JSON owned by the caller.
    pub draft: &'a str,
    /// Local Send Later selection, kept after the upload queue is cleared.
    pub send_later: Option<&'a str>,
    pub from_name: &'a str,
    pub from_address: &'a str,
    /// Display strings, e.g. `Ana Ruiz <ana@example.com>`.
    pub to: &'a [String],
    pub cc: &'a [String],
    pub bcc: &'a [String],
    pub subject: &'a str,
    pub snippet: &'a str,
    pub text: &'a str,
    /// The HTML version, when it has one (a signature).
    pub html: Option<&'a str>,
    /// A reply's threading: the original's Message-ID, and References.
    pub in_reply_to: Option<&'a str>,
    pub references: Option<&'a str>,
    /// What's attached, for the list.
    pub attachments: &'a [Attachment],
    /// The files from this computer, in order.
    pub files: &'a [DraftFile<'a>],
}

/// One of the files `DraftSave` gives a draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftFile<'a> {
    /// A copy of the file.
    Copy(&'a OutboxFile),
    /// One the draft saved over (`existing`) has saved already
    /// (`Store::saved_files`), kept as it is without reading it. A save
    /// naming one the draft doesn't have fails.
    Saved(&'a SavedFile),
}

/// A file saved with a draft, without its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedFile {
    /// Its place among the draft's files.
    pub position: usize,
    pub name: String,
    pub mime: String,
    pub size: u64,
}

/// A draft's copy on the server: its Graph id, or its IMAP mailbox and UID
/// (or, when the UID isn't known, its Message-ID there).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftCopy {
    pub mailbox: Option<String>,
    pub uid: Option<u32>,
    pub remote_id: Option<String>,
    pub message_id: Option<String>,
}

impl DraftCopy {
    fn exists(&self) -> bool {
        self.remote_id.is_some() || self.uid.is_some() || self.message_id.is_some()
    }

    fn same(&self, other: &DraftCopy) -> bool {
        match (&self.remote_id, &other.remote_id) {
            (Some(a), Some(b)) => a == b,
            _ => self.uid.is_some() && self.uid == other.uid && self.mailbox == other.mailbox,
        }
    }
}

/// A saved draft waiting to go to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftUpload {
    /// The draft's message row.
    pub message_id: i64,
    pub account_id: i64,
    /// The composer's draft as JSON.
    pub draft: String,
    pub saved_at: i64,
    /// The server copy it replaces, if it has one.
    pub copy: Option<DraftCopy>,
    /// That copy's attachments: what the draft's own attachments refer to.
    pub attachments: Vec<Attachment>,
}

/// A saved draft reserved for one send from the composer while its files
/// are read (`Store::reserve_draft_send`): `Store::queue_draft_send` queues
/// it, or `Store::release_draft_send` gives it up.
#[must_use = "a reserved draft is queued or released"]
#[derive(Debug, PartialEq, Eq)]
pub struct DraftReservation {
    draft: i64,
    /// This reservation's own: one made since for a new draft given the
    /// same id has another.
    token: i64,
}

/// What `Store::reserve_draft_send` found.
#[derive(Debug, PartialEq, Eq)]
pub enum DraftSend {
    /// Reserved for this send.
    Reserved(DraftReservation),
    /// Another send has it already: queued with it, or reading its files.
    Held,
    /// It's gone: sent or deleted.
    Gone,
}

/// What `Store::queue_draft_send` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueuedDraft {
    /// Queued with this outbox id, the draft held with it.
    Queued(i64),
    /// Another queued send holds the draft already.
    Held,
    /// It went while it was reserved: sent or deleted.
    Gone,
}

/// A server copy of a draft to delete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftRemoval {
    pub id: i64,
    pub copy: DraftCopy,
}

impl Store {
    /// Saves the composer's draft: updates `existing` (the draft it was
    /// opened from or saved as before) or makes a new row in the account's
    /// Drafts folder, and queues it for the server. A draft whose account
    /// changed starts over in the new one. Returns the draft's message id.
    pub fn save_draft(&mut self, existing: Option<i64>, save: &DraftSave, now: i64) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let id = save_in(&tx, existing, save, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Recovers a permanently failed send as an editable draft. The outbox
    /// and its copied files are removed only when the exact draft is saved,
    /// in the same transaction, so a restart cannot lose the failed email.
    pub fn save_failed_send(
        &mut self,
        outbox_id: i64,
        existing: Option<i64>,
        save: &DraftSave,
        now: i64,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        let id = save_in(&tx, existing, save, now)?;
        tx.execute("DELETE FROM outbox WHERE id = ?1", [outbox_id])?;
        tx.commit()?;
        Ok(id)
    }

    /// Whether a stored message is a draft: in its account's Drafts folder,
    /// or saved here and not uploaded yet.
    pub fn is_draft(&self, id: i64) -> Result<bool> {
        is_draft_in(&self.conn, id)
    }

    /// The drafts saved here that wait to be uploaded.
    pub fn waiting_drafts(&self) -> Result<HashSet<i64>> {
        self.conn
            .prepare_cached("SELECT message_id FROM draft_uploads")?
            .query_map([], |r| r.get(0))?
            .collect()
    }

    /// The draft as last saved here, while it waits to be uploaded.
    pub fn draft(&self, id: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT draft FROM draft_uploads WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    /// A draft's local Send Later selection, even after server upload.
    pub fn draft_send_later(&self, id: i64) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT send_later FROM draft_options WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    /// When the draft was last saved here, while it waits to be uploaded.
    /// Every save changes it.
    pub fn draft_saved_at(&self, id: i64) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT saved_at FROM draft_uploads WHERE message_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
    }

    /// The files saved with a draft, in order, without reading them.
    pub fn saved_files(&self, id: i64) -> Result<Vec<SavedFile>> {
        Ok(saved_rows(&self.conn, id)?
            .into_iter()
            .map(|(_, f)| f)
            .collect())
    }

    /// The files saved with a draft, in order.
    pub fn draft_files(&self, id: i64) -> Result<Vec<OutboxFile>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, mime, data FROM draft_files WHERE message_id = ?1 ORDER BY position",
        )?;
        stmt.query_map([id], |r| {
            Ok(OutboxFile {
                name: r.get(0)?,
                mime: r.get(1)?,
                data: r.get(2)?,
            })
        })?
        .collect()
    }

    /// Deletes a draft here, and queues its server copy for deleting.
    /// False if `id` isn't a draft.
    pub fn discard_draft(&mut self, id: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        if !is_draft_in(&tx, id)? {
            return Ok(false);
        }
        discard_in(&tx, id)?;
        tx.commit()?;
        Ok(true)
    }

    /// A queued send came from this draft: it isn't listed while it waits,
    /// and goes once it's sent (`discard_draft`). A send from the composer
    /// reserves the draft, then queues and holds in one step
    /// (`queue_draft_send`).
    pub fn hold_draft_for_send(&self, outbox_id: i64, draft: i64) -> Result<()> {
        hold_in(&self.conn, outbox_id, draft)
    }

    /// Whether a saved draft is already on its way, held by a queued send.
    pub fn draft_held(&self, draft: i64) -> Result<bool> {
        held_in(&self.conn, draft)
    }

    /// Whether a send has a saved draft reserved (`reserve_draft_send`),
    /// reading its files.
    pub fn draft_reserved(&self, draft: i64) -> Result<bool> {
        reserved_in(&self.conn, draft)
    }

    /// Reserves saved draft `draft` for a send from the composer, before its
    /// files are read without the store. One send per draft: no other can
    /// reserve it until this one is queued (`queue_draft_send`) or given up
    /// (`release_draft_send`). Saves still go, as the send carries its own
    /// copy; deleting the draft ends the reservation (`WATCH_SENDS`), and
    /// the send queues nothing. Any row with the id will do: a draft
    /// uploaded before its account listed a Drafts folder is in none
    /// (`is_draft`), but is still the composer's.
    pub fn reserve_draft_send(&self, draft: i64) -> Result<DraftSend> {
        if held_in(&self.conn, draft)? || reserved_in(&self.conn, draft)? {
            return Ok(DraftSend::Held);
        }
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1)",
            [draft],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok(DraftSend::Gone);
        }
        // Unique in this run, so no other opening of the store has it either.
        static LAST: AtomicI64 = AtomicI64::new(0);
        let token = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        self.conn.execute(
            "INSERT INTO draft_sends (draft, token) VALUES (?1, ?2)",
            params![draft, token],
        )?;
        Ok(DraftSend::Reserved(DraftReservation { draft, token }))
    }

    /// Queues the send `reserved` is for (as `queue_send`) and holds its
    /// draft with it (`hold_draft_for_send`), in one step, ending the
    /// reservation. Nothing is queued if the draft went meanwhile, sent or
    /// deleted, when its id may be a new draft's. Failing, it gives up the
    /// reservation, so the draft can be sent again.
    pub fn queue_draft_send(
        &mut self,
        reserved: DraftReservation,
        account_id: i64,
        json: &str,
        send_at: i64,
        files: &[OutboxFile],
    ) -> Result<QueuedDraft> {
        let queued = queue_reserved(&mut self.conn, &reserved, account_id, json, send_at, files);
        if queued.is_err() {
            release_in(&self.conn, &reserved)?;
        }
        queued
    }

    /// Gives up the send `reserved` is for, unqueued: the draft can be sent
    /// or discarded again.
    pub fn release_draft_send(&self, reserved: DraftReservation) -> Result<()> {
        release_in(&self.conn, &reserved)?;
        Ok(())
    }

    /// The account's drafts saved before `settled_before` (so quick saves
    /// in a row go up once), oldest first. Drafts waiting to be sent aren't
    /// uploaded: the send deletes them.
    pub fn draft_uploads(&self, account_id: i64, settled_before: i64) -> Result<Vec<DraftUpload>> {
        let queued: Vec<(i64, String, i64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT u.message_id, u.draft, u.saved_at, m.attachments
                 FROM draft_uploads u JOIN messages m ON m.id = u.message_id
                 WHERE m.account_id = ?1 AND u.saved_at <= ?2
                   AND u.message_id NOT IN
                       (SELECT draft_message FROM outbox WHERE draft_message IS NOT NULL)
                 ORDER BY u.saved_at",
            )?;
            stmt.query_map(params![account_id, settled_before], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_>>()?
        };
        queued
            .into_iter()
            .map(|(message_id, draft, saved_at, attachments)| {
                Ok(DraftUpload {
                    message_id,
                    account_id,
                    draft,
                    saved_at,
                    copy: server_copy(&self.conn, message_id)?,
                    attachments: attachments_from_json(&attachments),
                })
            })
            .collect()
    }

    /// Records that `upload` is on the server as `copy`, with these
    /// attachments. The copy it replaced is queued for deleting, as is the
    /// new one if the draft was discarded meanwhile. If it was saved again
    /// meanwhile, that save stays queued.
    pub fn draft_uploaded(
        &mut self,
        upload: &DraftUpload,
        copy: &DraftCopy,
        attachments: &[Attachment],
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let id = upload.message_id;
        let exists: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if !exists {
            queue_removal(&tx, upload.account_id, copy)?;
            return tx.commit();
        }
        if let Some(old) = server_copy(&tx, id)?.filter(|old| !old.same(copy)) {
            queue_removal(&tx, upload.account_id, &old)?;
        }
        if let (Some(mailbox), Some(uid)) = (&copy.mailbox, copy.uid) {
            // A stale row holding this location would break the unique index.
            tx.execute(
                "UPDATE messages SET mailbox = NULL, uid = NULL
                 WHERE account_id = ?1 AND mailbox = ?2 AND uid = ?3 AND id != ?4",
                params![upload.account_id, mailbox, uid, id],
            )?;
        }
        tx.execute(
            "UPDATE messages SET remote_id = ?2, mailbox = ?3, uid = ?4, message_id = ?5,
                remote_place = 'folder', attachments = ?6
             WHERE id = ?1",
            params![
                id,
                copy.remote_id,
                copy.mailbox,
                copy.uid,
                copy.message_id,
                json(attachments)
            ],
        )?;
        tx.execute(
            "INSERT INTO folder_members (folder_id, message_id, uid)
             SELECT id, ?2, ?3 FROM folders
             WHERE account_id = ?1 AND role = 'drafts' AND (?4 IS NULL OR remote_id = ?4)
             ORDER BY position LIMIT 1
             ON CONFLICT (folder_id, message_id) DO UPDATE SET uid = excluded.uid",
            params![upload.account_id, id, copy.uid, copy.mailbox],
        )?;
        tx.execute(
            "DELETE FROM draft_uploads WHERE message_id = ?1 AND saved_at = ?2",
            params![id, upload.saved_at],
        )?;
        tx.commit()
    }

    /// Gives up on uploading a draft (the server refuses it): it stays here.
    pub fn drop_draft_upload(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM draft_uploads WHERE message_id = ?1", [id])?;
        Ok(())
    }

    /// Server copies of the account's drafts waiting to be deleted.
    pub fn draft_removals(&self, account_id: i64) -> Result<Vec<DraftRemoval>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, mailbox, uid, remote_id, message_id FROM draft_removals
             WHERE account_id = ?1 ORDER BY id",
        )?;
        stmt.query_map([account_id], |r| {
            Ok(DraftRemoval {
                id: r.get(0)?,
                copy: DraftCopy {
                    mailbox: r.get(1)?,
                    uid: r.get(2)?,
                    remote_id: r.get(3)?,
                    message_id: r.get(4)?,
                },
            })
        })?
        .collect()
    }

    /// The server copy is gone (or won't go): forget it.
    pub fn draft_removed(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM draft_removals WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Whether a sync round has drafts to upload or delete.
    pub fn has_draft_work(&self, account_id: i64, settled_before: i64) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM draft_removals WHERE account_id = ?1)
                 OR EXISTS (SELECT 1 FROM draft_uploads u JOIN messages m ON m.id = u.message_id
                            WHERE m.account_id = ?1 AND u.saved_at <= ?2
                              AND u.message_id NOT IN
                                  (SELECT draft_message FROM outbox WHERE draft_message IS NOT NULL))",
            params![account_id, settled_before],
            |r| r.get(0),
        )
    }

    /// Whether the account has draft work a sync round hasn't tried yet:
    /// drafts saved after `saved_after` (Unix ms) to upload, or server
    /// copies to delete other than those in `tried` (`DraftRemoval::id`).
    pub fn has_draft_work_since(
        &self,
        account_id: i64,
        saved_after: i64,
        tried: &HashSet<i64>,
    ) -> Result<bool> {
        let removals: Vec<i64> = self
            .conn
            .prepare_cached("SELECT id FROM draft_removals WHERE account_id = ?1")?
            .query_map([account_id], |r| r.get(0))?
            .collect::<Result<_>>()?;
        if removals.iter().any(|id| !tried.contains(id)) {
            return Ok(true);
        }
        self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM draft_uploads u JOIN messages m ON m.id = u.message_id
                            WHERE m.account_id = ?1 AND u.saved_at > ?2
                              AND u.message_id NOT IN
                                  (SELECT draft_message FROM outbox WHERE draft_message IS NOT NULL))",
            params![account_id, saved_after],
            |r| r.get(0),
        )
    }

    /// The Message-ID a stored message replies to.
    pub fn in_reply_to(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT in_reply_to FROM messages WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten())
    }

    /// The newest stored message of the account with this Message-ID.
    pub fn find_message_id(&self, account_id: i64, message_id: &str) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND message_id = ?2
                 ORDER BY date DESC LIMIT 1",
                params![account_id, message_id],
                |r| r.get(0),
            )
            .optional()
    }
}

/// Writes the draft inside the caller's transaction.
fn save_in(conn: &Connection, existing: Option<i64>, save: &DraftSave, now: i64) -> Result<i64> {
    let (kept, moved) = match existing {
        Some(id) if is_draft_in(conn, id)? => {
            let account_id: i64 =
                conn.query_row("SELECT account_id FROM messages WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
            if account_id == save.account_id {
                (Some(id), None)
            } else {
                (None, Some(id))
            }
        }
        _ => (None, None),
    };
    let id = match kept {
        Some(id) => {
            // Until it's uploaded, the old copy's attachments are what
            // the draft's own refer to.
            let attachments = match server_copy(conn, id)? {
                Some(_) => None,
                None => Some(json(save.attachments)),
            };
            conn.execute(
                "UPDATE messages SET from_name = ?2, from_address = ?3, to_list = ?4,
                    cc_list = ?5, bcc_list = ?6, subject = ?7, snippet = ?8, date = ?9,
                    text_body = ?10, html_body = ?14, in_reply_to = ?11, refs = ?12,
                    attachments = COALESCE(?13, attachments)
                 WHERE id = ?1",
                params![
                    id,
                    save.from_name,
                    save.from_address,
                    json(save.to),
                    json(save.cc),
                    json(save.bcc),
                    save.subject,
                    save.snippet,
                    now,
                    save.text,
                    save.in_reply_to,
                    save.references,
                    attachments,
                    save.html
                ],
            )?;
            id
        }
        None => {
            let m = Incoming {
                account_id: save.account_id,
                in_reply_to: save.in_reply_to.map(str::to_owned),
                references: save.references.map(str::to_owned),
                from_name: save.from_name.to_owned(),
                from_address: save.from_address.to_owned(),
                to: save.to.to_vec(),
                cc: save.cc.to_vec(),
                bcc: save.bcc.to_vec(),
                subject: save.subject.to_owned(),
                snippet: save.snippet.to_owned(),
                date: now,
                text: save.text.to_owned(),
                html: save.html.map(str::to_owned),
                attachments: save.attachments.to_vec(),
                category: Category::People,
                ..Default::default()
            };
            insert_message(conn, &m, MessageState::Filed, false, Place::Folder)?
        }
    };
    conn.execute(
        "INSERT OR IGNORE INTO folder_members (folder_id, message_id)
         SELECT id, ?2 FROM folders WHERE account_id = ?1 AND role = 'drafts'
         ORDER BY position LIMIT 1",
        params![save.account_id, id],
    )?;
    if let Some(send_later) = save.send_later {
        conn.execute(
            "INSERT INTO draft_options (message_id, send_later) VALUES (?1, ?2)
             ON CONFLICT (message_id) DO UPDATE SET send_later = excluded.send_later",
            params![id, send_later],
        )?;
    } else {
        conn.execute("DELETE FROM draft_options WHERE message_id = ?1", [id])?;
    }
    // Saves within one millisecond still order.
    conn.execute(
        "INSERT INTO draft_uploads (message_id, draft, saved_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id) DO UPDATE SET draft = excluded.draft,
            saved_at = MAX(excluded.saved_at, draft_uploads.saved_at + 1)",
        params![id, save.draft, now],
    )?;
    if let Some(old) = moved {
        // Started over in another account, it takes its saved files along.
        conn.execute(
            "UPDATE draft_files SET message_id = ?2 WHERE message_id = ?1",
            params![old, id],
        )?;
        discard_in(conn, old)?;
    }
    save_files(conn, id, save.files)?;
    Ok(id)
}

/// Makes a draft's saved files `files`, in order. Autosaves mostly change
/// the text: files it has already stay as they are, moved if they were
/// reordered, and aren't read; a copy the same as the file saved in its
/// place isn't written again.
fn save_files(conn: &Connection, id: i64, files: &[DraftFile]) -> Result<()> {
    let saved = saved_rows(conn, id)?;
    let mut kept = vec![false; saved.len()];
    for (position, file) in files.iter().enumerate() {
        match *file {
            DraftFile::Saved(f) => {
                let i = saved
                    .iter()
                    .position(|(_, s)| s == f)
                    .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                let row = saved[i].0;
                if std::mem::replace(&mut kept[i], true) {
                    // Attached twice: the second is a copy of the first.
                    conn.execute(
                        "INSERT INTO draft_files (message_id, position, name, mime, data)
                         SELECT message_id, ?2, name, mime, data FROM draft_files WHERE id = ?1",
                        params![row, position as i64],
                    )?;
                } else if f.position != position {
                    conn.execute(
                        "UPDATE draft_files SET position = ?2 WHERE id = ?1",
                        params![row, position as i64],
                    )?;
                }
            }
            DraftFile::Copy(f) => {
                let same = saved.iter().enumerate().find(|(i, (_, s))| {
                    !kept[*i]
                        && s.position == position
                        && s.name == f.name
                        && s.mime == f.mime
                        && s.size == f.data.len() as u64
                });
                if let Some((i, (row, _))) = same
                    && conn.query_row(
                        "SELECT data = ?2 FROM draft_files WHERE id = ?1",
                        params![row, f.data],
                        |r| r.get(0),
                    )?
                {
                    kept[i] = true;
                    continue;
                }
                conn.execute(
                    "INSERT INTO draft_files (message_id, position, name, mime, data)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, position as i64, f.name, f.mime, f.data],
                )?;
            }
        }
    }
    for ((row, _), kept) in saved.iter().zip(kept) {
        if !kept {
            conn.execute("DELETE FROM draft_files WHERE id = ?1", [row])?;
        }
    }
    Ok(())
}

/// A draft's saved files with their row ids, in order, without their bytes
/// (SQLite tells a BLOB's length without reading it).
fn saved_rows(conn: &Connection, id: i64) -> Result<Vec<(i64, SavedFile)>> {
    let mut stmt = conn.prepare(
        "SELECT id, position, name, mime, length(data) FROM draft_files
         WHERE message_id = ?1 ORDER BY position",
    )?;
    stmt.query_map([id], |r| {
        Ok((
            r.get(0)?,
            SavedFile {
                position: r.get::<_, i64>(1)? as usize,
                name: r.get(2)?,
                mime: r.get(3)?,
                size: r.get::<_, i64>(4)? as u64,
            },
        ))
    })?
    .collect()
}

fn held_in(conn: &Connection, draft: i64) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE draft_message = ?1)",
        [draft],
        |r| r.get(0),
    )
}

fn hold_in(conn: &Connection, outbox_id: i64, draft: i64) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET draft_message = ?2 WHERE id = ?1",
        params![outbox_id, draft],
    )?;
    Ok(())
}

fn reserved_in(conn: &Connection, draft: i64) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM draft_sends WHERE draft = ?1)",
        [draft],
        |r| r.get(0),
    )
}

/// Ends a reservation. False if it had ended already, with its draft's row.
fn release_in(conn: &Connection, reserved: &DraftReservation) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM draft_sends WHERE draft = ?1 AND token = ?2",
        params![reserved.draft, reserved.token],
    )? == 1)
}

/// `Store::queue_draft_send`'s transaction.
fn queue_reserved(
    conn: &mut Connection,
    reserved: &DraftReservation,
    account_id: i64,
    json: &str,
    send_at: i64,
    files: &[OutboxFile],
) -> Result<QueuedDraft> {
    let tx = conn.transaction()?;
    if !release_in(&tx, reserved)? {
        return Ok(QueuedDraft::Gone);
    }
    let queued = if held_in(&tx, reserved.draft)? {
        QueuedDraft::Held
    } else {
        let id = queue_send_in(&tx, account_id, json, send_at, files)?;
        hold_in(&tx, id, reserved.draft)?;
        QueuedDraft::Queued(id)
    };
    tx.commit()?;
    Ok(queued)
}

fn is_draft_in(conn: &Connection, id: i64) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM draft_uploads WHERE message_id = ?1)
             OR EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                        WHERE fm.message_id = ?1 AND f.role = 'drafts')",
        [id],
        |r| r.get(0),
    )
}

/// Where the server keeps a draft, if it's there: by its Graph id, or in
/// the Drafts folder by UID (else Message-ID); a draft found elsewhere first
/// (Gmail's All Mail) is still deleted from Drafts.
fn server_copy(conn: &Connection, id: i64) -> Result<Option<DraftCopy>> {
    type Row = (
        Option<String>,
        Option<String>,
        Option<u32>,
        Option<String>,
        Option<String>,
        Option<u32>,
    );
    let row: Option<Row> = conn
        .query_row(
            "SELECT m.remote_id, m.mailbox, m.uid, m.message_id, f.remote_id, fm.uid
             FROM messages m
             LEFT JOIN folder_members fm ON fm.message_id = m.id AND fm.folder_id IN
                 (SELECT id FROM folders WHERE account_id = m.account_id AND role = 'drafts')
             LEFT JOIN folders f ON f.id = fm.folder_id
             WHERE m.id = ?1 LIMIT 1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()?;
    let Some((remote_id, mailbox, uid, message_id, drafts, drafts_uid)) = row else {
        return Ok(None);
    };
    let (mailbox, uid) = match drafts {
        Some(drafts) => {
            let uid = drafts_uid.or(uid.filter(|_| mailbox.as_deref() == Some(drafts.as_str())));
            (Some(drafts), uid)
        }
        None => (mailbox, uid),
    };
    let copy = DraftCopy {
        mailbox,
        uid,
        remote_id,
        message_id,
    };
    Ok(copy.exists().then_some(copy))
}

fn queue_removal(conn: &Connection, account_id: i64, copy: &DraftCopy) -> Result<()> {
    if !copy.exists() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO draft_removals (account_id, mailbox, uid, remote_id, message_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account_id,
            copy.mailbox,
            copy.uid,
            copy.remote_id,
            copy.message_id
        ],
    )?;
    Ok(())
}

/// Deletes a draft's row (its queued save and files go with it) after
/// queuing its server copy for deleting.
fn discard_in(conn: &Connection, id: i64) -> Result<()> {
    let account_id: Option<i64> = conn
        .query_row("SELECT account_id FROM messages WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(account_id) = account_id else {
        return Ok(());
    };
    if let Some(copy) = server_copy(conn, id)? {
        queue_removal(conn, account_id, &copy)?;
    }
    conn.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
