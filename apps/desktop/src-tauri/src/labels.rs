//! The user's own labels (see `spark_store::labels`), and what happens when
//! one goes on or off mail. Mirrored by `src/labels.ts`.

use spark_mail::Engine;
use spark_store::{Label, LabelDraft, Relabeled, now_ms};
use tauri::{AppHandle, Emitter, State};

use crate::mailbox::{Mailbox, text};

/// In the order they were made; none in the demo.
#[tauri::command]
pub fn list_labels(mailbox: State<'_, Mailbox>) -> Result<Vec<Label>, String> {
    if !mailbox.live() {
        return Ok(Vec::new());
    }
    mailbox.live.engine.store().labels().map_err(text)
}

/// Makes a label (`id` null) or changes one. With a new name, the label's
/// copies on Gmail and Outlook follow.
#[tauri::command]
pub fn save_label(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    id: Option<i64>,
    label: LabelDraft,
) -> Result<Label, String> {
    live(&mailbox)?;
    let saved = mailbox
        .live
        .engine
        .store()
        .save_label(id, &label, now_ms())
        .map_err(text)?;
    defined(&app);
    crate::automation::own_labels_changed(&app);
    changed(&app, &mailbox, &saved.changed);
    Ok(saved.label)
}

/// Deletes a label, taking it off its mail here and on the servers.
#[tauri::command]
pub fn delete_label(app: AppHandle, mailbox: State<'_, Mailbox>, id: i64) -> Result<(), String> {
    live(&mailbox)?;
    let was_on = mailbox.live.engine.store().delete_label(id).map_err(text)?;
    defined(&app);
    crate::automation::own_labels_changed(&app);
    changed(&app, &mailbox, &was_on);
    Ok(())
}

/// Puts a label on these emails, or takes it off, as the user chose.
#[tauri::command]
pub fn label_messages(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    messages: Vec<i64>,
    label: i64,
    on: bool,
) -> Result<(), String> {
    live(&mailbox)?;
    let relabeled = mailbox
        .live
        .engine
        .store()
        .set_label(&messages, label, on)
        .map_err(text)?;
    changed(&app, &mailbox, &relabeled);
    if on {
        went_on(&app, &mailbox.live.engine, &relabeled.messages);
    }
    Ok(())
}

/// The user put a label on emails `ids`, here or, as a sync just saw, in
/// Gmail, Outlook or on another computer. Everything that goes by labels
/// going on (rules) is told from here. Mail that had the label all along
/// when it was made isn't among them. Call it without holding the store.
pub(crate) fn went_on(app: &AppHandle, engine: &Engine, ids: &[i64]) {
    crate::rules::labeled(app, engine, ids);
}

/// The labels changed, and with them which Gmail folders are one
/// (`FolderView::label`).
fn defined(app: &AppHandle) {
    let _ = app.emit("labels-changed", ());
    let _ = app.emit("folders-changed", ());
}

/// Tells the UI of mail whose labels changed, and gets the change to its
/// servers.
fn changed(app: &AppHandle, mailbox: &Mailbox, relabeled: &Relabeled) {
    if !relabeled.messages.is_empty() {
        let _ = app.emit("mailbox-changed", ());
    }
    for account in &relabeled.accounts {
        mailbox.live.nudge(*account);
    }
}

fn live(mailbox: &Mailbox) -> Result<(), String> {
    if mailbox.live() {
        Ok(())
    } else {
        Err("Add an account first: labels go on your own mail.".into())
    }
}
