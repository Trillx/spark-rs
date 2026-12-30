//! New-mail notifications: Windows toasts with the New Mail sound. Clicking
//! one brings the window forward and opens the message (`open-message`).
//! Mail with a sign-in code (`spark_mail::sign_in_code`) gets a button that
//! copies the code without opening anything. Calendar alerts (`alerts.rs`)
//! show here too, with buttons.
//!
//! An app without an installer has to introduce itself to Windows before its
//! toasts show: `register` writes its name and icon under
//! `HKCU\Software\Classes\AppUserModelId\<identifier>`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use spark_alerts::{Alert, NotifyFor, Told, reminder_alerts, returned_alerts};
use spark_mail::Engine;
use spark_store::{Message, MessageState, Patch, Reminder, Store, now_ms};
use tauri::{AppHandle, Emitter, Manager};

use crate::background;
use crate::mailbox::Mailbox;
use crate::prefs::{AfterCodeCopy, PrefsState};

/// The arguments of a toast's Copy button.
const COPY_CODE: &str = "copy-code";

/// Introduces the app to Windows' notification system. Run at every start:
/// it also follows the app's icon file if the data folder moved.
pub fn register(app: &AppHandle) {
    #[cfg(windows)]
    if let Err(e) = toast::register(app) {
        eprintln!("spark-rs: notifications may not show: {e}");
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// The emails notified about lately.
static TOLD: Mutex<Told> = Mutex::new(Told::new());

/// Notifies about mail that just arrived in an account, as the user's
/// Settings → Notifications say, and about those of `ids` in `by_rule`,
/// which a rule says to notify about, whatever they say but Off. Each email
/// once. Quiet while the window is in front by default.
pub fn new_mail(app: &AppHandle, engine: &Engine, account_id: i64, ids: &[i64], by_rule: &[i64]) {
    let prefs = app.state::<PrefsState>().get();
    if prefs.notify == NotifyFor::Off || (!prefs.notify_in_front && background::in_front(app)) {
        return;
    }
    let codes = prefs.code_alerts.then_some(now_ms());
    let alerts = spark_alerts::new_mail(
        &engine.store(),
        &mut TOLD.lock().unwrap(),
        account_id,
        ids,
        by_rule,
        prefs.notify,
        codes,
    );
    show_batch(&alerts, prefs.sound, |alert, sound| show(app, alert, sound));
}

/// A rejected toast mustn't silence the others (the sign-in code comes
/// last). Only the first one Windows accepts plays the sound.
fn show_batch(
    alerts: &[Alert],
    mut sound: bool,
    mut send: impl FnMut(&Alert, bool) -> Result<(), String>,
) {
    for alert in alerts {
        match send(alert, sound) {
            Ok(()) => sound = false,
            Err(e) => eprintln!("spark-rs: couldn't show a notification: {e}"),
        }
    }
}

/// Snoozed mail is back in the Inbox: one notification per message, or one
/// for all if there are many, unless Settings → Notifications turned them
/// off.
pub fn snooze_returned(app: &AppHandle, engine: &Engine, ids: &[i64]) {
    let prefs = app.state::<PrefsState>().get();
    if !prefs.snooze_alert || (!prefs.notify_in_front && background::in_front(app)) {
        return;
    }
    // Not the ones that woke into Blocked: their sender was blocked meanwhile.
    let returned: Vec<Message> = {
        let store = engine.store();
        ids.iter()
            .filter_map(|&id| store.message(id).ok().flatten())
            .filter(|m| m.state == MessageState::Inbox)
            .collect()
    };
    show_batch(&returned_alerts(&returned), prefs.sound, |alert, sound| {
        show(app, alert, sound)
    });
}

/// Reminders that came due: Spark's reminder, with the subject and who it
/// went to or came from; a click opens the email it came back as.
pub fn reminders_due(app: &AppHandle, due: &[Reminder]) {
    if due.is_empty() {
        return;
    }
    let prefs = app.state::<PrefsState>().get();
    if !prefs.notify_in_front && background::in_front(app) {
        return;
    }
    show_batch(&reminder_alerts(due), prefs.sound, |alert, sound| {
        show(app, alert, sound)
    });
}

/// Shown the first time closing the window leaves the app running.
pub fn kept_running(app: &AppHandle) {
    let alert = Alert {
        title: "spark-rs is still running".into(),
        lines: vec![
            "It keeps checking for mail. To quit, right-click its icon in the notification area."
                .into(),
        ],
        attribution: None,
        message: None,
        code: None,
    };
    if let Err(e) = show(app, &alert, false) {
        eprintln!("spark-rs: couldn't show a notification: {e}");
    }
}

/// An agent's email waits in the outbox; while the window isn't in front,
/// a notification says so, since only the app can undo it.
pub fn agent_sending(app: &AppHandle, agent: &str, to: &str, subject: &str) {
    if background::in_front(app) {
        return;
    }
    let alert = Alert {
        title: format!("{agent} is sending an email"),
        lines: vec![
            format!("To {to}: {subject}"),
            "Open spark-rs within 30 seconds to undo it.".into(),
        ],
        attribution: None,
        message: None,
        code: None,
    };
    let sound = app.state::<PrefsState>().get().sound;
    if let Err(e) = show(app, &alert, sound) {
        eprintln!("spark-rs: couldn't show a notification: {e}");
    }
}

/// The Email Focus reminder's tag: a new one replaces the last, and coming
/// back takes it down.
const FOCUS_TAG: &str = "email-focus";

/// An Email Focus reminder is up and hasn't been taken down.
static FOCUS_SHOWN: AtomicBool = AtomicBool::new(false);

/// An Email Focus time with Remind me came while spark-rs isn't in front
/// (Settings → Home Screen). Clicking it brings back the window, on the Home
/// Screen.
#[tauri::command]
pub fn focus_reminder(app: AppHandle, new_emails: u32) -> Result<(), String> {
    if background::in_front(&app) {
        return Ok(());
    }
    let sound = app.state::<PrefsState>().get().sound;
    show_tagged(&app, &focus_alert(new_emails), sound, Some(FOCUS_TAG))?;
    FOCUS_SHOWN.store(true, Ordering::Relaxed);
    Ok(())
}

/// spark-rs is back in front, so the Email Focus reminder has done its job:
/// take it down, as Spark does.
pub fn withdraw_focus_reminder(app: &AppHandle) {
    if !FOCUS_SHOWN.swap(false, Ordering::Relaxed) {
        return;
    }
    #[cfg(windows)]
    if let Err(e) = toast::remove(app, FOCUS_TAG) {
        eprintln!("spark-rs: couldn't take down the Email Focus reminder: {e}");
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Spark's wording for the Email Focus reminder.
pub fn focus_alert(new_emails: u32) -> Alert {
    let line = match new_emails {
        0 => "There are no new emails".to_string(),
        1 => "You've got 1 new email".to_string(),
        n => format!("You've got {n} new emails"),
    };
    Alert {
        title: "It's time for Email Focus!".into(),
        lines: vec![line],
        attribution: None,
        message: None,
        code: None,
    }
}

/// Settings → Notifications → Send a test notification.
#[tauri::command]
pub fn test_notification(app: AppHandle) -> Result<(), String> {
    let sound = app.state::<PrefsState>().get().sound;
    let alert = Alert {
        title: "spark-rs".into(),
        lines: vec!["New mail will look like this.".into()],
        attribution: None,
        message: None,
        code: None,
    };
    show(&app, &alert, sound)
}

/// Keep unusually long subjects or sender names from crowding the other
/// fields out of the toast. Shorten before escaping so entities stay whole.
fn toast_text(text: &str) -> String {
    match text.char_indices().nth(160) {
        Some((end, _)) => escape(&text[..end]) + "…",
        None => escape(text),
    }
}

/// The toast as Windows' XML schema.
fn toast_xml(alert: &Alert, sound: bool) -> String {
    let mut texts = format!("<text>{}</text>", toast_text(&alert.title));
    for line in alert.lines.iter().take(2) {
        texts += &format!("<text>{}</text>", toast_text(line));
    }
    if let Some(attribution) = &alert.attribution {
        texts += &format!(
            r#"<text placement="attribution">{}</text>"#,
            toast_text(attribution)
        );
    }
    let audio = if sound {
        r#"<audio src="ms-winsoundevent:Notification.Mail"/>"#
    } else {
        r#"<audio silent="true"/>"#
    };
    // Foreground, so the click comes to this process, which copies without
    // showing the window.
    let actions = match (&alert.code, alert.message) {
        (Some(code), Some(_)) => format!(
            r#"<actions><action activationType="foreground" arguments="{COPY_CODE}" content="Copy {}"/></actions>"#,
            escape(code)
        ),
        _ => String::new(),
    };
    format!(
        r#"<toast><visual><binding template="ToastGeneric">{texts}</binding></visual>{actions}{audio}</toast>"#
    )
}

/// Escapes text for XML, dropping the control characters XML can't carry
/// (they turn up in subjects).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A click on a toast or one of its buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Click {
    /// The button's arguments; empty for the toast itself.
    pub button: String,
    /// The item picked in the toast's drop-down, by id.
    pub choice: Option<String>,
}

fn show(app: &AppHandle, alert: &Alert, sound: bool) -> Result<(), String> {
    show_tagged(app, alert, sound, None)
}

/// Shows an alert; one with a `tag` replaces the last with it, and can be taken down.
fn show_tagged(
    app: &AppHandle,
    alert: &Alert,
    sound: bool,
    tag: Option<&str>,
) -> Result<(), String> {
    let message = alert.message;
    let code = alert.code.clone();
    let clicked = app.clone();
    show_xml_tagged(app, &toast_xml(alert, sound), None, tag, move |click| {
        if let (COPY_CODE, Some(id), Some(code)) = (click.button.as_str(), message, &code) {
            copy_code(&clicked, id, code);
            return;
        }
        background::show(&clicked);
        if let Some(id) = message {
            let _ = clicked.emit("open-message", id);
        }
    })
}

/// A toast's Copy button: the code goes on the clipboard, and its email is
/// marked as Settings → Notifications says. The clipboard is opened on the
/// main thread, for the window it owns (`clipboard::set_text`).
fn copy_code(app: &AppHandle, id: i64, code: &str) {
    let on_main = app.clone();
    let code = code.to_owned();
    let ran = app.run_on_main_thread(move || {
        if let Err(e) = clipboard::set_text(&on_main, &code) {
            eprintln!("spark-rs: couldn't copy the sign-in code: {e}");
            return;
        }
        // Not on the main thread: marking waits for the store, which a sync
        // may be holding.
        let app = on_main.clone();
        tauri::async_runtime::spawn_blocking(move || mark_after_copy(&app, id));
    });
    if let Err(e) = ran {
        eprintln!("spark-rs: couldn't copy the sign-in code: {e}");
    }
}

/// Marks email `id` once its code is copied, and tells the window and the
/// account's worker.
fn mark_after_copy(app: &AppHandle, id: i64) {
    let after = app.state::<PrefsState>().get().after_code_copy;
    let mailbox = app.state::<Mailbox>();
    let marked = mark_copied(&mut mailbox.live.engine.store(), id, after, now_ms());
    match marked {
        Ok(Some(account)) => {
            let _ = app.emit("mailbox-changed", ());
            mailbox.live.nudge(account);
        }
        Ok(None) => {}
        Err(e) => eprintln!("spark-rs: couldn't mark the email whose code was copied: {e}"),
    }
}

/// Marks email `id`'s conversation read or Done once its code is copied,
/// as the Inbox's own buttons would: Done takes the emails kept where it
/// is. Returns its account if anything changed.
fn mark_copied(
    store: &mut Store,
    id: i64,
    after: AfterCodeCopy,
    now: i64,
) -> spark_store::Result<Option<i64>> {
    let Some(copied) = store.message(id)? else {
        return Ok(None);
    };
    let mut changed = false;
    for other in store.conversation_of(id)? {
        let Some(m) = store.message(other)? else {
            continue;
        };
        let patch = match after {
            AfterCodeCopy::Keep => continue,
            AfterCodeCopy::Read if m.unread => Patch {
                unread: Some(false),
                ..Patch::default()
            },
            AfterCodeCopy::Done
                if copied.state == MessageState::Inbox && m.state == copied.state =>
            {
                Patch {
                    state: Some(MessageState::Done),
                    ..Patch::default()
                }
            }
            _ => continue,
        };
        changed |= store.update(other, &patch, now)?.is_some();
    }
    Ok(changed.then_some(copied.account_id))
}

/// Shows a toast written in Windows' XML schema; `on_click` runs for a
/// click on it or on one of its foreground buttons. `expires` (Unix ms)
/// takes it out of the notification center then.
pub fn show_xml(
    app: &AppHandle,
    xml: &str,
    expires: Option<i64>,
    on_click: impl Fn(Click) + Send + 'static,
) -> Result<(), String> {
    show_xml_tagged(app, xml, expires, None, on_click)
}

fn show_xml_tagged(
    app: &AppHandle,
    xml: &str,
    expires: Option<i64>,
    tag: Option<&str>,
    on_click: impl Fn(Click) + Send + 'static,
) -> Result<(), String> {
    #[cfg(windows)]
    return toast::show(app, xml, expires, tag, on_click);
    #[cfg(not(windows))]
    {
        let _ = (app, xml, expires, tag, on_click);
        Err("Notifications are only available on Windows for now.".into())
    }
}

/// Text on the Windows clipboard, for a toast's Copy button: the window
/// may be hidden, so the web view's clipboard can't do it.
#[cfg(windows)]
mod clipboard {
    use std::{ptr, thread, time::Duration};

    use tauri::{AppHandle, Manager};
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};

    /// The `CF_UNICODETEXT` format: UTF-16 ending in a zero.
    const UNICODE_TEXT: u32 = 13;

    /// Run on the main thread. The clipboard is opened for the main window
    /// (hidden or not): emptied with no owner, it takes no text.
    pub fn set_text(app: &AppHandle, text: &str) -> Result<(), String> {
        let owner = app
            .get_webview_window("main")
            .ok_or("the main window is gone")?
            .hwnd()
            .map_err(|e| e.to_string())?;
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // Another app may have it open for a moment.
        let mut tries = 0;
        while unsafe { OpenClipboard(Some(owner)) }.is_err() {
            tries += 1;
            if tries == 10 {
                return Err("another app is using the clipboard".into());
            }
            thread::sleep(Duration::from_millis(25));
        }
        let set = unsafe {
            EmptyClipboard().and_then(|()| {
                let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
                let target = GlobalLock(memory).cast::<u16>();
                if target.is_null() {
                    let _ = GlobalFree(Some(memory));
                    return Err(windows::core::Error::from_thread());
                }
                ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                let _ = GlobalUnlock(memory);
                // The clipboard owns the memory once it takes it.
                SetClipboardData(UNICODE_TEXT, Some(HANDLE(memory.0)))
                    .map(drop)
                    .inspect_err(|_| {
                        let _ = GlobalFree(Some(memory));
                    })
            })
        };
        let _ = unsafe { CloseClipboard() };
        set.map_err(|e| e.to_string())
    }
}

#[cfg(not(windows))]
mod clipboard {
    use tauri::AppHandle;

    pub fn set_text(_app: &AppHandle, _text: &str) -> Result<(), String> {
        Err("Copying from a notification is only available on Windows.".into())
    }
}

#[cfg(windows)]
mod toast {
    use std::fs;
    use std::sync::Mutex;

    use tauri::{AppHandle, Manager};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::{DateTime, IReference, PropertyValue, TypedEventHandler};
    use windows::UI::Notifications::{
        NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::{HSTRING, IInspectable, Interface};

    use super::Click;

    const ICON: &[u8] = include_bytes!("../icons/128x128@2x.png");

    /// Recent toasts. Holding them keeps their click handlers alive while
    /// they wait in the notification center.
    static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
    const KEEP: usize = 20;

    pub fn register(app: &AppHandle) -> Result<(), String> {
        let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        let icon = dir.join("notification-icon.png");
        if fs::read(&icon).ok().as_deref() != Some(ICON) {
            fs::create_dir_all(&dir)
                .and_then(|()| fs::write(&icon, ICON))
                .map_err(|e| format!("couldn't write {}: {e}", icon.display()))?;
        }
        let key = windows_registry::CURRENT_USER
            .create(format!(
                r"Software\Classes\AppUserModelId\{}",
                app.config().identifier
            ))
            .and_then(|key| {
                key.set_string("DisplayName", &app.package_info().name)?;
                key.set_string("IconUri", icon.to_string_lossy())?;
                Ok(key)
            });
        key.map(drop)
            .map_err(|e| format!("couldn't register with Windows: {e}"))
    }

    /// 100 ns ticks between 1601-01-01 (Windows' epoch) and 1970-01-01.
    const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;

    /// Toasts with a tag are in this group, so they can be found again.
    const GROUP: &str = "spark-rs";

    pub fn show(
        app: &AppHandle,
        xml: &str,
        expires: Option<i64>,
        tag: Option<&str>,
        on_click: impl Fn(Click) + Send + 'static,
    ) -> Result<(), String> {
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
            &app.config().identifier,
        ))
        .map_err(|e| e.to_string())?;
        match notifier.Setting() {
            Ok(NotificationSetting::Enabled) | Err(_) => {}
            Ok(_) => {
                return Err(
                    "Windows has notifications turned off for spark-rs. Turn them on in \
                     Windows Settings → System → Notifications."
                        .into(),
                );
            }
        }
        let doc = XmlDocument::new().map_err(|e| e.to_string())?;
        doc.LoadXml(&HSTRING::from(xml))
            .map_err(|e| e.to_string())?;
        let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| e.to_string())?;
        if let Some(at) = expires {
            let time = DateTime {
                UniversalTime: at * 10_000 + UNIX_EPOCH_TICKS,
            };
            let expiry = PropertyValue::CreateDateTime(time)
                .and_then(|v| v.cast::<IReference<DateTime>>())
                .map_err(|e| e.to_string())?;
            toast
                .SetExpirationTime(&expiry)
                .map_err(|e| e.to_string())?;
        }
        if let Some(tag) = tag {
            toast
                .SetTag(&HSTRING::from(tag))
                .and_then(|()| toast.SetGroup(&HSTRING::from(GROUP)))
                .map_err(|e| e.to_string())?;
        }
        toast
            .Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, args| {
                    on_click(click(args.as_ref()));
                    Ok(())
                },
            ))
            .map_err(|e| e.to_string())?;
        notifier.Show(&toast).map_err(|e| e.to_string())?;

        let mut shown = SHOWN.lock().unwrap();
        if shown.len() == KEEP {
            shown.remove(0);
        }
        shown.push(toast);
        Ok(())
    }

    /// The button and drop-down choice behind an activation.
    fn click(args: Option<&IInspectable>) -> Click {
        let Some(args) = args.and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()) else {
            return Click::default();
        };
        let button = args
            .Arguments()
            .map(|a| a.to_string_lossy())
            .unwrap_or_default();
        let choice = args.UserInput().ok().and_then(|input| {
            let first = input.First().ok()?;
            let pair = first.Current().ok()?;
            let value = pair.Value().ok()?.cast::<IReference<HSTRING>>().ok()?;
            Some(value.Value().ok()?.to_string_lossy())
        });
        Click { button, choice }
    }

    /// Takes the toast with `tag` out of the notification center.
    pub fn remove(app: &AppHandle, tag: &str) -> Result<(), String> {
        ToastNotificationManager::History()
            .and_then(|history| {
                history.RemoveGroupedTagWithId(
                    &HSTRING::from(tag),
                    &HSTRING::from(GROUP),
                    &HSTRING::from(&app.config().identifier),
                )
            })
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use spark_store::{AccountKind, Added, Incoming, NewAccount};

    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    #[test]
    fn the_focus_reminder_counts_new_mail() {
        assert_eq!(focus_alert(0).lines, vec!["There are no new emails"]);
        assert_eq!(focus_alert(1).lines, vec!["You've got 1 new email"]);
        let alert = focus_alert(12);
        assert_eq!(alert.title, "It's time for Email Focus!");
        assert_eq!(alert.lines, vec!["You've got 12 new emails"]);
        assert_eq!(alert.message, None);
    }

    #[test]
    fn a_rejected_toast_does_not_swallow_the_next_alert_or_its_sound() {
        let alerts = [focus_alert(1), focus_alert(2), focus_alert(3)];
        for sound in [true, false] {
            let mut attempts = Vec::new();
            show_batch(&alerts, sound, |_, play| {
                attempts.push(play);
                if attempts.len() == 1 {
                    Err("rejected".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(attempts, [sound, sound, false]);
        }
    }

    #[test]
    fn a_code_toast_has_a_copy_button() {
        let alert = Alert {
            title: "Fernway".into(),
            lines: vec!["Your sign-in code".into()],
            attribution: None,
            message: Some(1),
            code: Some("482911".into()),
        };
        assert!(toast_xml(&alert, false).contains(
            r#"</visual><actions><action activationType="foreground" arguments="copy-code" content="Copy 482911"/></actions><audio"#
        ));
        let plain = Alert {
            code: None,
            ..alert
        };
        assert!(!toast_xml(&plain, false).contains("<actions>"));
    }

    #[test]
    fn copying_a_code_marks_its_conversation_as_asked() {
        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email: "me@x.com",
                name: "Me",
                label: "Me",
                config: "{}",
            })
            .unwrap()
            .id;
        let mut add = |uid: u32, reply_to: Option<&str>| {
            let incoming = Incoming {
                account_id: account,
                mailbox: Some("INBOX".into()),
                uid: Some(uid),
                message_id: Some(format!("{uid}@fernway.example")),
                in_reply_to: reply_to.map(str::to_owned),
                from_name: "Fernway".into(),
                from_address: "no-reply@fernway.example".into(),
                subject: "Your sign-in code".into(),
                date: NOW - 1_000 + i64::from(uid),
                unread: true,
                sign_in_code: Some("482913".into()),
                ..Default::default()
            };
            match store.add_incoming(&incoming, false).unwrap() {
                Added::New(id) => id,
                other => panic!("not stored: {other:?}"),
            }
        };
        let older = add(1, None);
        let newer = add(2, Some("1@fernway.example"));
        drop(add);
        let read = |store: &Store, id| store.message(id).unwrap().unwrap();

        assert_eq!(
            mark_copied(&mut store, newer, AfterCodeCopy::Keep, NOW).unwrap(),
            None
        );
        assert!(read(&store, older).unread && read(&store, newer).unread);

        // From the older email's toast too, the newer one is marked.
        assert_eq!(
            mark_copied(&mut store, older, AfterCodeCopy::Read, NOW).unwrap(),
            Some(account)
        );
        assert!(!read(&store, older).unread && !read(&store, newer).unread);
        // Nothing left to mark.
        assert_eq!(
            mark_copied(&mut store, newer, AfterCodeCopy::Read, NOW).unwrap(),
            None
        );

        assert_eq!(
            mark_copied(&mut store, older, AfterCodeCopy::Done, NOW).unwrap(),
            Some(account)
        );
        assert_eq!(read(&store, older).state, MessageState::Done);
        assert_eq!(read(&store, newer).state, MessageState::Done);
        assert_eq!(
            mark_copied(&mut store, 999, AfterCodeCopy::Done, NOW).unwrap(),
            None
        );
    }

    #[test]
    fn long_toast_text_ends_between_characters_and_entities() {
        let text = "📩&".repeat(80);
        assert_eq!(toast_text(&text), "📩&amp;".repeat(80));
        assert_eq!(toast_text(&text.repeat(100)), "📩&amp;".repeat(80) + "…");
    }

    #[test]
    fn toast_xml_escapes_text_and_picks_the_sound() {
        let alert = Alert {
            title: "Ana <ana@x.com>".into(),
            lines: vec!["Q&A\u{b}\u{fffe}\u{ffff}\ttomorrow".into()],
            attribution: Some("Work".into()),
            message: Some(1),
            code: None,
        };
        assert_eq!(
            toast_xml(&alert, true),
            r#"<toast><visual><binding template="ToastGeneric"><text>Ana &lt;ana@x.com&gt;</text><text>Q&amp;A tomorrow</text><text placement="attribution">Work</text></binding></visual><audio src="ms-winsoundevent:Notification.Mail"/></toast>"#
        );
        assert!(toast_xml(&alert, false).ends_with(r#"<audio silent="true"/></toast>"#));
    }
}
