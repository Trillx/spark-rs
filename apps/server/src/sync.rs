//! Fetches new mail for every account and notifies the devices about it.
//!
//! The desktop app is still in charge of the mailbox, so the engine here is
//! a second copy's: of what changes, only what the user does on a phone goes
//! to the mail servers. The user's rules don't run here yet, so mail one
//! would file away notifies.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use spark_alerts::{Alert, NotifyFor, Told};
use spark_mail::engine::{SETTLE_MS, password_key, token_key};
use spark_mail::{AccountConfig, CutShort, Engine, Round, Watch};
use spark_store::{Account, Store, now_ms};
use tokio::sync::Notify;

use crate::devices::Devices;
use crate::files::{JsonFile, Secrets};
use crate::push::{Delivered, Note, Pusher};

/// How often an inbox IDLE doesn't watch is checked, as in the desktop app.
const INBOX_EVERY: Duration = Duration::from_secs(30);
/// How often one it does watch is, and every account's folders are listed.
const SWEEP_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long after a failure the next try is, doubling up to `SWEEP_EVERY`.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// How often to look for accounts the user added or signed in to beside the
/// running server.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// How long after a change on a phone it goes to the mail server: Undo has
/// until then.
const PUSH_AFTER: Duration = Duration::from_millis(SETTLE_MS as u64 + 500);
/// Recent notifications the app lists.
const RECENT: usize = 50;
/// Of a notification's text, so it fits what push services take (4 KB).
const BODY_CHARS: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub notify: NotifyFor,
}

/// A notification that went out, for the app's list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sent {
    /// Unix ms.
    pub at: i64,
    #[serde(flatten)]
    pub note: Note,
}

/// How an account is doing.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub signed_in: bool,
    pub last_sync: Option<i64>,
    pub problem: Option<String>,
}

pub struct Server {
    pub engine: Engine,
    pub devices: Devices,
    pub pusher: Pusher,
    secrets: Arc<Secrets>,
    settings: JsonFile,
    recent: JsonFile,
    told: Mutex<Told>,
    status: Mutex<HashMap<i64, Status>>,
    /// Has an account checked now rather than when it's due.
    wake: Mutex<HashMap<i64, Arc<Notify>>>,
}

impl Server {
    pub fn open(data: &Path, secrets: Arc<Secrets>) -> Result<Self> {
        let store = Store::open(&data.join("mail.sqlite")).context("Couldn't open the mailbox")?;
        Ok(Self {
            engine: Engine::new(Arc::new(Mutex::new(store)), secrets.clone())
                .second_copy()
                .with_attachment_cache(data.join("attachments")),
            devices: Devices::open(data),
            pusher: Pusher::open(&secrets)?,
            secrets,
            settings: JsonFile::new(data.join("settings.json")),
            recent: JsonFile::new(data.join("recent.json")),
            told: Mutex::new(Told::new()),
            status: Mutex::new(HashMap::new()),
            wake: Mutex::new(HashMap::new()),
        })
    }

    pub fn settings(&self) -> Result<Settings> {
        self.settings.read()
    }

    pub fn set_settings(&self, new: Settings) -> Result<()> {
        self.settings.update(|settings| *settings = new)
    }

    pub fn recent(&self) -> Result<VecDeque<Sent>> {
        self.recent.read()
    }

    pub fn status(&self, account_id: i64) -> Status {
        let status = self.status.lock().unwrap();
        status.get(&account_id).cloned().unwrap_or_default()
    }

    /// Keeps every account in sync, until the program ends. One added
    /// meanwhile (`spark-server add`) joins in.
    pub async fn run(self: &Arc<Self>) -> Result<()> {
        let mut known = HashSet::new();
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            let accounts = self.engine.store().accounts()?;
            for account in accounts {
                if known.insert(account.id) {
                    let server = self.clone();
                    tasks.spawn(async move { server.keep_synced(&account).await });
                }
            }
            self.wake_snoozed()?;
            tokio::select! {
                Some(ended) = tasks.join_next() => ended?,
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    }

    /// Brings back mail whose snooze is over. The desktop app, which it was
    /// snoozed in, tells the mail server it's unread again, if it still is
    /// snoozed there.
    fn wake_snoozed(&self) -> Result<()> {
        let store = self.engine.store();
        for id in store.wake_snoozed(now_ms())? {
            store.drop_pending(id)?;
        }
        Ok(())
    }

    fn waker(&self, account_id: i64) -> Arc<Notify> {
        let mut wake = self.wake.lock().unwrap();
        wake.entry(account_id).or_default().clone()
    }

    /// Has a change to `account_id`'s mail go to its mail server soon.
    pub fn push_soon(&self, account_id: i64) {
        let wake = self.waker(account_id);
        tokio::spawn(async move {
            tokio::time::sleep(PUSH_AFTER).await;
            wake.notify_one();
        });
    }

    async fn keep_synced(self: &Arc<Self>, account: &Account) {
        while !signed_in(&self.secrets, account) {
            tokio::time::sleep(LOOK_EVERY).await;
        }
        self.tell_status(account.id, |status| status.signed_in = true);
        let wake = self.waker(account.id);
        let watching = AtomicBool::new(false);
        tokio::join!(
            self.watch(account, &wake, &watching),
            self.fetch(account, &wake, &watching)
        );
    }

    /// Keeps IDLE on an IMAP inbox, so new mail is fetched as it arrives.
    /// Returns for an account it can't watch.
    async fn watch(&self, account: &Account, wake: &Notify, watching: &AtomicBool) {
        let never = Notify::new();
        let mut retry = RETRY_AFTER;
        loop {
            let started = Instant::now();
            let ended = self
                .engine
                .watch_inbox(account.id, &never, watching, || wake.notify_one())
                .await;
            watching.store(false, Ordering::Relaxed);
            match ended {
                Ok(Watch::Unwatched) => return,
                Ok(Watch::Restart) => {}
                Err(e) => eprintln!("spark-server: watching {}: {e}", account.label),
            }
            if started.elapsed() >= SWEEP_EVERY {
                retry = RETRY_AFTER;
            }
            tokio::time::sleep(retry).await;
            retry = (retry * 2).min(SWEEP_EVERY);
        }
    }

    async fn fetch(self: &Arc<Self>, account: &Account, wake: &Notify, watching: &AtomicBool) {
        let mut swept: Option<Instant> = None;
        let mut retry = RETRY_AFTER;
        loop {
            let sweep = swept.is_none_or(|at| at.elapsed() >= SWEEP_EVERY);
            let round = Round {
                fetch: true,
                repair: sweep,
                list_folders: sweep,
                ..Default::default()
            };
            // What came in before a round failed is told of now or never.
            let (arrived, failed) = match self.engine.run_round(account.id, &round).await {
                Ok(report) => (report.arrived, None),
                Err(CutShort { error, report }) => (report.arrived, Some(error)),
            };
            self.new_mail(account.id, &arrived);
            let wait = if let Some(e) = failed {
                eprintln!("spark-server: checking {}: {e}", account.label);
                self.tell_status(account.id, |status| status.problem = Some(e.to_string()));
                let wait = retry;
                retry = (retry * 2).min(SWEEP_EVERY);
                wait
            } else {
                self.tell_status(account.id, |status| {
                    status.last_sync = Some(now_ms());
                    status.problem = None;
                });
                retry = RETRY_AFTER;
                if sweep {
                    swept = Some(Instant::now());
                }
                if watching.load(Ordering::Relaxed) {
                    SWEEP_EVERY
                } else {
                    INBOX_EVERY
                }
            };
            tokio::select! {
                () = wake.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    fn tell_status(&self, account_id: i64, change: impl FnOnce(&mut Status)) {
        change(self.status.lock().unwrap().entry(account_id).or_default());
    }

    fn new_mail(self: &Arc<Self>, account_id: i64, arrived: &[i64]) {
        if arrived.is_empty() {
            return;
        }
        let notify = self.settings().unwrap_or_default().notify;
        let alerts = spark_alerts::new_mail(
            &self.engine.store(),
            &mut self.told.lock().unwrap(),
            account_id,
            arrived,
            &[],
            notify,
            Some(now_ms()),
        );
        for alert in alerts {
            let note = note(alert);
            let kept = self.recent.update(|recent: &mut VecDeque<Sent>| {
                recent.push_front(Sent {
                    at: now_ms(),
                    note: note.clone(),
                });
                recent.truncate(RECENT);
            });
            if let Err(e) = kept {
                eprintln!("spark-server: {e:#}");
            }
            // Beside the sync: a push service that's down is tried for a while.
            let server = self.clone();
            tokio::spawn(async move { server.notify(&note).await });
        }
    }

    /// Sends `note` to every device with notifications on, all at once.
    async fn notify(&self, note: &Note) {
        let devices = match self.devices.list() {
            Ok(devices) => devices,
            Err(e) => return eprintln!("spark-server: {e:#}"),
        };
        futures_util::future::join_all(devices.iter().filter(|d| d.push.is_some()).map(
            |device| async move {
                if let Err(e) = self.notify_one(device.id, note).await {
                    eprintln!("spark-server: notifying {}: {e:#}", device.name);
                }
            },
        ))
        .await;
    }

    /// Sends `note` to device `id`. False if it has notifications off, or
    /// its push service says they are now.
    pub async fn notify_one(&self, id: u32, note: &Note) -> Result<bool> {
        let device = self.devices.list()?.into_iter().find(|d| d.id == id);
        let Some(push) = device.and_then(|d| d.push) else {
            return Ok(false);
        };
        match self.pusher.send(&push, note, now_ms()).await? {
            Delivered::Yes => Ok(true),
            Delivered::Gone => {
                self.devices.push_gone(&push)?;
                Ok(false)
            }
        }
    }
}

/// Whether the server has what it takes to open `account`.
pub fn signed_in(secrets: &Secrets, account: &Account) -> bool {
    let key = match spark_mail::engine::config(account) {
        Ok(
            AccountConfig::Microsoft { .. }
            | AccountConfig::Imap {
                google: Some(_), ..
            },
        ) => token_key(account.id),
        _ => password_key(account.id),
    };
    matches!(secrets.get(&key), Ok(Some(_)))
}

/// What a phone shows for `alert`.
fn note(alert: Alert) -> Note {
    let mut lines = alert.lines;
    lines.extend(alert.attribution);
    let text = lines.join("\n");
    let mut body: String = text.chars().take(BODY_CHARS).collect();
    if body.len() < text.len() {
        body.push('…');
    }
    Note {
        title: alert.title.chars().take(BODY_CHARS).collect(),
        body,
        tag: match alert.message {
            Some(id) => format!("mail-{id}"),
            None => "mail".into(),
        },
    }
}

/// Whether account ids mean the same accounts in both lists: those of
/// `old` that `new` gives to another address, or doesn't have.
pub fn changed_accounts(old: &[Account], new: &[Account]) -> Vec<i64> {
    let new: HashSet<(i64, &str)> = new.iter().map(|a| (a.id, a.email.as_str())).collect();
    old.iter()
        .filter(|a| !new.contains(&(a.id, a.email.as_str())))
        .map(|a| a.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_email_fits_a_notification() {
        let alert = Alert {
            title: "Ana".into(),
            lines: vec!["Lunch?".into(), "é".repeat(5_000)],
            attribution: Some("Work".into()),
            message: Some(7),
            code: None,
        };
        let note = note(alert);
        assert!(note.body.starts_with("Lunch?\né") && note.body.ends_with('…'));
        assert_eq!(note.tag, "mail-7");
        assert!(serde_json::to_vec(&note).unwrap().len() < 3_900);
    }
}
