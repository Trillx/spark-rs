//! Fetches new mail for every account and notifies the devices about it, and
//! sends what the user writes on them.
//!
//! The desktop app has a mailbox of its own, so the engine here is a second
//! copy's: of what changes, only what the user does on a phone goes to the
//! mail servers. What those don't know, such as a snooze, the two copies tell
//! each other (`shared`). The user's rules don't run here yet, so mail one
//! would file away notifies.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use spark_alerts::{Alert, NotifyFor, Told, events};
use spark_mail::draft::Draft;
use spark_mail::engine::{SETTLE_MS, SendOutcome, password_key, token_key};
use spark_mail::{AccountConfig, CutShort, Engine, Round, Watch};
use spark_store::{Account, Folder, Message, Store, now_ms};
use tokio::sync::Notify;

use crate::ai::Ai;
use crate::alerts::EventAlerts;
use crate::brief::Briefs;
use crate::calendar::{self, Span};
use crate::connections::Connections;
use crate::devices::Devices;
use crate::files::{JsonFile, Secrets};
use crate::mail::{self, Badge};
use crate::push::{Delivered, Note, Pusher};
use crate::quiet::{self, QuietTimes};
use crate::write::Uploads;

/// How often an inbox IDLE doesn't watch is checked, as in the desktop app.
const INBOX_EVERY: Duration = Duration::from_secs(30);
/// How often one it does watch is, and every account's folders are listed.
const SWEEP_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often the calendars' coming two weeks are read, for alerts before events.
const CALENDARS_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long after a failure the next try is, doubling up to `SWEEP_EVERY`.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// How often to look for accounts the user added or signed in to beside the
/// running server.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// How long after a change on a phone it goes to the mail server: Undo has
/// until then.
const PUSH_AFTER: Duration = Duration::from_millis(SETTLE_MS as u64 + 500);
/// How long the app waits for a check it asked for, or a mail server's
/// answer to a search.
const REFRESH_WAIT: Duration = Duration::from_secs(20);
/// How often to look for mail whose time to go out has come.
const SEND_EVERY: Duration = Duration::from_secs(1);
/// When, after mail goes out, to look in the Sent folder for its copy, until
/// it's there: a mail server may take a moment to file it.
const SENT_CHECKS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(9),
    Duration::from_secs(10),
];
/// How long a mail server has to file sent mail in Sent itself, before this
/// one does.
const SENT_COPY_AFTER_MS: i64 = 12_000;
/// Recent notifications the app lists.
const RECENT: usize = 50;
/// Of a notification's text, so it fits what push services take (4 KB).
const BODY_CHARS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub notify: NotifyFor,
    pub badge: Badge,
    /// Alerts before events.
    pub events: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notify: NotifyFor::default(),
            badge: Badge::default(),
            events: true,
        }
    }
}

/// A notification that went out, for the app's list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sent {
    /// Unix ms.
    pub at: i64,
    #[serde(flatten)]
    pub note: Note,
    /// It came in a quiet time and hasn't gone out: it waits for the end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// Whether a notification waits while it's quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    Yes,
    /// The user is waiting for it, or it can't wait.
    No,
}

/// How an account is doing.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub signed_in: bool,
    pub last_sync: Option<i64>,
    pub problem: Option<String>,
    /// When the last check that ended, well or not, began.
    #[serde(skip)]
    began: Option<Instant>,
}

/// What the app wants of an account's next check, beside new mail.
#[derive(Default)]
struct Asks {
    /// Folders to bring up to date, by their stored ids.
    folders: HashSet<i64>,
    /// Older mail than there is here, from the Inbox and these folders.
    older_inbox: bool,
    older_folders: HashSet<i64>,
}

pub struct Server {
    pub engine: Engine,
    pub devices: Devices,
    pub pusher: Pusher,
    pub uploads: Uploads,
    /// The messages sent lately from phones, by the names those gave them,
    /// with their outbox ids, newest first.
    pub sent_keys: Mutex<VecDeque<(String, i64)>>,
    pub ai: Ai,
    pub connections: Arc<Connections>,
    pub briefs: Briefs,
    pub event_alerts: EventAlerts,
    pub quiet: QuietTimes,
    /// The calendars were read since the start, so an event canceled while
    /// the server was off won't alert.
    calendars_read: AtomicBool,
    secrets: Arc<Secrets>,
    settings: JsonFile,
    recent: JsonFile,
    told: Mutex<Told>,
    status: Mutex<HashMap<i64, Status>>,
    asks: Mutex<HashMap<i64, Asks>>,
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
            uploads: Uploads::new(data.join("uploads")),
            sent_keys: Mutex::new(VecDeque::new()),
            ai: Ai::open(data, secrets.clone()),
            connections: Arc::new(Connections::open(data, secrets.clone())),
            briefs: Briefs::default(),
            event_alerts: EventAlerts::open(data),
            quiet: QuietTimes::open(data),
            calendars_read: AtomicBool::new(false),
            secrets,
            settings: JsonFile::new(data.join("settings.json")),
            recent: JsonFile::new(data.join("recent.json")),
            told: Mutex::new(Told::new()),
            status: Mutex::new(HashMap::new()),
            asks: Mutex::new(HashMap::new()),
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
        self.engine.store().requeue_interrupted_sends()?;
        let mut known = HashSet::new();
        let mut tasks = tokio::task::JoinSet::new();
        let server = self.clone();
        tasks.spawn(async move { server.keep_calendars_read().await });
        let mut noted = None;
        loop {
            let accounts = self.engine.store().accounts()?;
            for account in accounts {
                if known.insert(account.id) {
                    let server = self.clone();
                    tasks.spawn(async move { server.keep_synced(&account).await });
                }
            }
            self.wake_snoozed()?;
            self.wake_reminders()?;
            self.alert_events()?;
            self.tell_held()?;
            self.note_shared(&mut noted)?;
            tokio::select! {
                Some(ended) = tasks.join_next() => ended?,
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    }

    /// Brings back mail whose snooze is over, and tells the devices. The
    /// mail servers don't hear it's unread again: mail snoozed in the desktop
    /// app may be read there by now, which tells them itself if not.
    fn wake_snoozed(self: &Arc<Self>) -> Result<()> {
        let back: Vec<Message> = {
            let store = self.engine.store();
            let mut back = Vec::new();
            for id in store.wake_snoozed(now_ms())? {
                store.drop_pending(id)?;
                back.extend(store.message(id)?);
            }
            back
        };
        if self.settings()?.notify != NotifyFor::Off {
            self.tell(spark_alerts::returned_alerts(&back));
        }
        Ok(())
    }

    /// Brings back mail with a reminder whose time has come, and tells the
    /// devices. The mail servers are asked for an answer first.
    fn wake_reminders(self: &Arc<Self>) -> Result<()> {
        let synced = {
            let status = self.status.lock().unwrap();
            let synced = status
                .iter()
                .filter_map(|(&id, s)| Some((id, s.last_sync?)));
            synced.collect()
        };
        let woken = self.engine.store().wake_reminders(now_ms(), &synced)?;
        for account in woken.check {
            self.waker(account).notify_one();
        }
        if self.settings()?.notify != NotifyFor::Off {
            self.tell(spark_alerts::reminder_alerts(&woken.due));
        }
        Ok(())
    }

    /// Tells the devices of the events whose alert time has come.
    fn alert_events(self: &Arc<Self>) -> Result<()> {
        // Not told of later either: by then it's no longer time.
        let muted = self
            .quiet
            .mutes_events(now_ms(), self.event_alerts.zone()?)?;
        if self.settings()?.events && !muted && self.calendars_read.load(Ordering::Relaxed) {
            let due = self.event_alerts.due(&self.engine.store(), now_ms())?;
            for note in due {
                self.tell_note(note, Waits::No);
            }
        }
        Ok(())
    }

    /// Whether the devices are left in peace now.
    fn is_quiet(&self) -> Result<bool> {
        self.quiet.is_quiet(now_ms(), self.event_alerts.zone()?)
    }

    /// Tells the devices what waited, once it's no longer quiet.
    fn tell_held(self: &Arc<Self>) -> Result<()> {
        if let Some(note) = self.over_quiet()? {
            self.send_out(note);
        }
        Ok(())
    }

    /// What waited for the end of a quiet time that's now over, in one
    /// notification, without the mail dealt with meanwhile.
    fn over_quiet(&self) -> Result<Option<Note>> {
        if !self.recent()?.iter().any(|sent| sent.held) || self.is_quiet()? {
            return Ok(None);
        }
        let mut held: Vec<Note> = self.recent.update(|recent: &mut VecDeque<Sent>| {
            let waited = recent.iter_mut().filter(|sent| sent.held);
            waited
                .map(|sent| {
                    sent.held = false;
                    sent.note.clone()
                })
                .collect()
        })?;
        if self.settings()?.notify == NotifyFor::Off {
            return Ok(None);
        }
        let store = self.engine.store();
        held.retain(|note| {
            let id = note.tag.strip_prefix("mail-");
            let Some(id) = id.and_then(|id| id.parse().ok()) else {
                return true;
            };
            let message = store.message(id).ok().flatten();
            message.is_some_and(|m| quiet::still_waits(&m))
        });
        Ok(quiet::sum_up(held))
    }

    /// Reads the coming weeks of every calendar now and then, while events
    /// alert: their times change elsewhere.
    async fn keep_calendars_read(&self) {
        let mut read: Option<Instant> = None;
        loop {
            let due = read.is_none_or(|at| at.elapsed() >= CALENDARS_EVERY);
            if due && self.settings().unwrap_or_default().events {
                let (start, end) = events::span(now_ms());
                if let Err(e) = calendar::refresh(self, Span { start, end }).await {
                    eprintln!("spark-server: reading the calendars: {e}");
                }
                read = Some(Instant::now());
                self.calendars_read.store(true, Ordering::Relaxed);
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Checks for new mail now, along with `folders`, and with `older` for
    /// older mail there too: in the Inbox if there are no folders. Returns
    /// once that's done, or `REFRESH_WAIT` is up.
    pub async fn refresh(&self, folders: &[Folder], older: bool) -> Result<()> {
        let mut accounts: HashSet<i64> = {
            let known = self.engine.store().accounts()?;
            known.into_iter().map(|a| a.id).collect()
        };
        accounts.retain(|&id| {
            self.status(id).signed_in
                && (folders.is_empty() || folders.iter().any(|f| f.account_id == id))
        });
        let asked = Instant::now();
        for &id in &accounts {
            {
                let mut asks = self.asks.lock().unwrap();
                let asks = asks.entry(id).or_default();
                let own = folders.iter().filter(|f| f.account_id == id).map(|f| f.id);
                if older {
                    asks.older_folders.extend(own);
                    asks.older_inbox |= folders.is_empty();
                } else {
                    asks.folders.extend(own);
                }
            }
            self.waker(id).notify_one();
        }
        while asked.elapsed() < REFRESH_WAIT
            && accounts
                .iter()
                .any(|&id| self.status(id).began.is_none_or(|began| began < asked))
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Puts a search to the accounts' mail servers, which have mail that
    /// isn't here. Returns how many emails that brought.
    pub async fn search_servers(&self, query: &str, account: Option<i64>) -> Result<usize> {
        let mut accounts = self.engine.store().accounts()?;
        accounts.retain(|a| account.is_none_or(|id| a.id == id) && self.status(a.id).signed_in);
        let searches = accounts.iter().map(|account| async move {
            let search = self.engine.search_server(account.id, query);
            match tokio::time::timeout(REFRESH_WAIT, search).await {
                Ok(Ok(found)) => found,
                Ok(Err(e)) => {
                    eprintln!("spark-server: searching {}: {e}", account.label);
                    0
                }
                Err(_) => {
                    eprintln!("spark-server: searching {}: no answer", account.label);
                    0
                }
            }
        });
        let found = futures_util::future::join_all(searches).await;
        Ok(found.into_iter().sum())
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

    /// `push_soon` for every account.
    pub fn push_all_soon(&self) {
        let accounts = self.engine.store().accounts().unwrap_or_default();
        for account in accounts {
            self.push_soon(account.id);
        }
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
            self.fetch(account, &wake, &watching),
            self.send_as_due(account)
        );
    }

    /// Sends the account's mail as its time comes, beside its checks for new
    /// mail, which can take a while.
    async fn send_as_due(self: &Arc<Self>, account: &Account) {
        loop {
            let tried = self
                .engine
                .send_due_each(account.id, |_| {}, |outcome| self.went(account, outcome))
                .await;
            if let Err(e) = tried {
                eprintln!("spark-server: sending from {}: {e}", account.label);
            }
            tokio::time::sleep(SEND_EVERY).await;
        }
    }

    /// Brings in the copy of an email that's out, or tells the user of one
    /// that isn't.
    fn went(self: &Arc<Self>, account: &Account, outcome: SendOutcome) {
        match &outcome.result {
            Ok(true) => {
                let (server, id) = (self.clone(), account.id);
                tokio::spawn(async move { server.find_copy(id, outcome.message_id).await });
            }
            // It's tried again.
            Ok(false) => {}
            Err(e) => {
                eprintln!("spark-server: sending from {}: {e}", account.label);
                if !outcome.queued {
                    self.not_sent(outcome.id);
                }
                if let Err(e) = self.tell_unsent(&outcome, &e.to_string()) {
                    eprintln!("spark-server: {e:#}");
                }
            }
        }
    }

    /// Looks in the Sent folder for the copy of the email just sent as
    /// `message_id`, and puts one there if the mail server hasn't.
    async fn find_copy(&self, account_id: i64, message_id: Option<String>) {
        for wait in SENT_CHECKS {
            tokio::time::sleep(wait).await;
            let found = message_id
                .as_deref()
                .map(|id| self.engine.has_message_id(account_id, id));
            if matches!(found, Some(Ok(true))) {
                return;
            }
            self.file_copies(account_id).await;
            // Asked after filing, which makes the folder if there's none.
            if let Ok(Some(sent)) = self.engine.sent_folder_id(account_id) {
                let mut asks = self.asks.lock().unwrap();
                asks.entry(account_id).or_default().folders.insert(sent);
            }
            self.waker(account_id).notify_one();
        }
    }

    /// Puts sent mail in Sent, where the mail server had its chance to.
    async fn file_copies(&self, account_id: i64) {
        let before = now_ms() - SENT_COPY_AFTER_MS;
        if let Err(e) = self.engine.file_sent_copies(account_id, before).await {
            eprintln!("spark-server: filing sent mail: {e}");
        }
    }

    fn tell_unsent(self: &Arc<Self>, outcome: &SendOutcome, why: &str) -> Result<()> {
        let store = self.engine.store();
        let subject = match (outcome.draft_id, store.outbox_draft(outcome.id)?) {
            (Some(id), _) => store.message(id)?.map(|m| m.subject),
            (None, Some(json)) => Some(serde_json::from_str::<Draft>(&json)?.subject),
            (None, None) => None,
        };
        drop(store);
        let subject = subject.filter(|s| !s.trim().is_empty());
        let subject = subject.as_deref().unwrap_or("(no subject)");
        let why = why.trim_end_matches('.');
        let (title, then, tag) = match outcome.draft_id {
            _ if outcome.queued => ("Not sent yet", "It keeps trying.", "scheduled".into()),
            Some(id) => ("Not sent", "It's in Drafts.", format!("draft-{id}")),
            None => ("Not sent", "", "unsent".into()),
        };
        let note = short_note(
            &format!("{title}: {subject}"),
            format!("{why}. {then}").trim_end(),
            tag,
        );
        // One that's tried again may yet go out by itself.
        let waits = if outcome.queued {
            Waits::Yes
        } else {
            Waits::No
        };
        self.tell_note(note, waits);
        Ok(())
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
            let began = Instant::now();
            let sweep = swept.is_none_or(|at| at.elapsed() >= SWEEP_EVERY);
            let mut asks = {
                let mut asks = self.asks.lock().unwrap();
                asks.remove(&account.id).unwrap_or_default()
            };
            if sweep {
                self.file_copies(account.id).await;
                // For the user's own replies to show in their conversations.
                let sent = self.engine.sent_folder_id(account.id);
                asks.folders.extend(sent.ok().flatten());
            }
            let round = Round {
                fetch: true,
                repair: sweep,
                list_folders: sweep,
                folders: asks.folders.into_iter().collect(),
                older_inbox: asks.older_inbox,
                older_folders: asks.older_folders.into_iter().collect(),
            };
            // What came in before a round failed is told of now or never.
            let (arrived, failed) = match self.engine.run_round(account.id, &round).await {
                Ok(report) => (report.arrived, None),
                Err(CutShort { error, report }) => (report.arrived, Some(error)),
            };
            self.new_mail(account.id, &arrived);
            self.tell_status(account.id, |status| status.began = Some(began));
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

    pub fn tell_status(&self, account_id: i64, change: impl FnOnce(&mut Status)) {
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
        self.tell(alerts);
    }

    /// Sends each of `alerts` to the devices, and lists it in the app.
    fn tell(self: &Arc<Self>, alerts: Vec<Alert>) {
        for alert in alerts {
            let waits = match alert.code {
                // It's good for minutes, and the user just asked for it.
                Some(_) => Waits::No,
                None => Waits::Yes,
            };
            self.tell_note(note(alert), waits);
        }
    }

    /// Sends `note` to the devices, or has it wait while it's quiet, and
    /// lists it in the app.
    fn tell_note(self: &Arc<Self>, note: Note, waits: Waits) {
        let held = waits == Waits::Yes
            && self.is_quiet().unwrap_or_else(|e| {
                eprintln!("spark-server: {e:#}");
                false
            });
        let kept = self.recent.update(|recent: &mut VecDeque<Sent>| {
            recent.push_front(Sent {
                at: now_ms(),
                note: note.clone(),
                held,
            });
            recent.truncate(RECENT);
        });
        let lost = kept.is_err();
        if let Err(e) = kept {
            eprintln!("spark-server: {e:#}");
        }
        if !held || lost {
            self.send_out(note);
        }
    }

    fn send_out(self: &Arc<Self>, note: Note) {
        // Beside the sync: a push service that's down is tried for a while.
        let server = self.clone();
        tokio::spawn(async move { server.notify(&note).await });
    }

    /// The number for the app's icon.
    fn badge(&self) -> Result<Option<usize>> {
        let counts = self.settings()?.badge;
        if counts == Badge::Off {
            return Ok(None);
        }
        let cards = mail::inbox(&self.engine.store(), None, |_| 0)?;
        Ok(Some(mail::badge(&cards, counts)))
    }

    /// Sends `note` to every device with notifications on, all at once.
    async fn notify(&self, note: &Note) {
        let note = &Note {
            badge: self.badge().unwrap_or_default(),
            ..note.clone()
        };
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
    let tag = match alert.message {
        Some(id) => format!("mail-{id}"),
        // An empty tag keeps separate batches (including other accounts
        // and returning snoozes) from replacing each other on the phone.
        None => String::new(),
    };
    short_note(&alert.title, &lines.join("\n"), tag)
}

/// A note no longer than push services take.
pub fn short_note(title: &str, text: &str, tag: String) -> Note {
    let mut body: String = text.chars().take(BODY_CHARS).collect();
    if body.len() < text.len() {
        body.push('…');
    }
    Note {
        title: title.chars().take(BODY_CHARS).collect(),
        body,
        tag,
        badge: None,
        until: None,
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
    use spark_store::{AccountKind, Incoming, NewAccount, Patch};

    use super::*;
    use crate::files::TestDir;

    #[tokio::test]
    async fn mail_in_a_quiet_time_is_told_of_after_it() {
        let dir = TestDir::new("held");
        let secrets = Arc::new(Secrets::open(&dir.0, &dir.0).unwrap());
        let server = Arc::new(Server::open(&dir.0, secrets).unwrap());
        let new = NewAccount {
            kind: AccountKind::Imap,
            email: "me@example.com",
            name: "Me",
            label: "Work",
            config: "{}",
        };
        let account = server.engine.store().add_account(&new).unwrap();
        let arrives = |uid: u32, code: Option<&str>| {
            let incoming = Incoming {
                account_id: account.id,
                mailbox: Some("INBOX".into()),
                uid: Some(uid),
                message_id: Some(format!("<{uid}@x>")),
                from_name: "Ana".into(),
                from_address: "ana@example.com".into(),
                subject: format!("Email {uid}"),
                date: now_ms(),
                unread: true,
                sign_in_code: code.map(Into::into),
                ..Default::default()
            };
            let mut store = server.engine.store();
            store.add_incoming(&incoming, false).unwrap();
            let id = store.find_message_id(account.id, &format!("<{uid}@x>"));
            let id = id.unwrap().unwrap();
            drop(store);
            server.new_mail(account.id, &[id]);
            id
        };
        let held = || -> Vec<bool> { server.recent().unwrap().iter().map(|s| s.held).collect() };

        arrives(1, None);
        assert_eq!(held(), [false], "it isn't quiet");
        server.quiet.pause(Some(now_ms() + 60_000)).unwrap();
        let read = arrives(2, None);
        arrives(3, None);
        arrives(4, Some("123456"));
        arrives(5, None);
        assert_eq!(held(), [true, false, true, true, false], "a code comes");
        assert_eq!(server.over_quiet().unwrap(), None, "it's still quiet");

        let patch = Patch {
            unread: Some(false),
            ..Default::default()
        };
        let mut store = server.engine.store();
        store.update(read, &patch, now_ms()).unwrap();
        drop(store);
        server.quiet.pause(None).unwrap();
        let note = server.over_quiet().unwrap().unwrap();
        assert_eq!(note.title, "2 notifications while it was quiet");
        assert_eq!(note.body, "Ana: Email 5\nAna: Email 3");
        assert_eq!(held(), [false; 5]);
        assert_eq!(server.over_quiet().unwrap(), None, "once");
    }

    #[test]
    fn grouped_mail_does_not_replace_another_accounts_notification() {
        let summary = note(Alert {
            title: "4 new emails".into(),
            lines: vec!["From Ana and Bob".into()],
            attribution: Some("Work".into()),
            message: None,
            code: None,
        });
        assert!(summary.tag.is_empty());
        assert!(summary.body.ends_with("Work"));
    }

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
