//! Inbox automation: Spark's Auto-Labels and Auto-Drafts, run on this
//! computer with the user's own AI provider. A worker looks at new inbox
//! mail a few emails at a time: AI gives each one of Spark's labels and says
//! whether it needs a reply, and for those that do, it writes a reply that
//! waits in Drafts. The store keeps what was decided (`spark_store`'s
//! `automation`); the sync rounds put labels and drafts on the server.
//!
//! The same requests ask which of the user's own labels an email fits, for
//! those AI puts on (`spark_store`'s `labels`). They're in every account,
//! whether inbox automation is on there or not.

mod prompts;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use spark_ai::{AiClient, ChatRequest, StopReason};
use spark_mail::draft::Draft;
use spark_mail::{Engine, OwnDraft, signature};
use spark_store::{
    AccountKind, AiLabel, AutoLabel, AutomationSettings, Candidate, Category, DRAFT_GRACE_MS,
    DraftInstruction, DraftOption, MessageState, Store, now_ms,
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use crate::ai::{AiState, describe, redact};
use crate::mailbox::{Mailbox, text};
use crate::thread_window::Editing;
use prompts::{Ask, Email, Sorted, User, Writing};

/// Emails sorted with one request.
const BATCH: usize = 8;
/// Replies looked for at a time.
const DRAFTS_PER_ROUND: usize = 3;
/// How often the workers look without being woken, and after AI failed.
const LOOK_EVERY: Duration = Duration::from_secs(60);
const AFTER_FAILING: Duration = Duration::from_secs(5 * 60);
/// How often untouched auto-drafts are cleaned up.
const CLEANUP_EVERY: Duration = Duration::from_secs(60 * 60);
/// Earlier emails of a conversation a reply reads first.
const EARLIER: usize = 4;

const NOTHING_TO_DRAFT: &str = "There was nothing in this email to reply to.";

/// The two workers: one sorts new mail, the other writes the replies due,
/// so a reply being written never holds up labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Worker {
    Sorting,
    Drafting,
}

pub struct Automation {
    sorting: Notify,
    drafting: Notify,
    /// Why each worker's last round couldn't finish, by `Worker`; `None`
    /// once one does. Settings shows the first.
    problems: Mutex<[Option<String>; 2]>,
    /// Emails a reply is being written for, so one isn't written twice.
    writing: Mutex<HashSet<i64>>,
}

impl Automation {
    pub fn new() -> Self {
        Self {
            sorting: Notify::new(),
            drafting: Notify::new(),
            problems: Mutex::new([None, None]),
            writing: Mutex::new(HashSet::new()),
        }
    }

    /// Why it isn't working now, if it isn't.
    fn shown(&self) -> Option<String> {
        self.problems
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .next()
            .cloned()
    }

    /// What `worker` found wrong, if anything: Settings hears of a change
    /// (`inbox-automation-problem`) while it's open.
    fn problem(&self, app: &AppHandle, worker: Worker, problem: Option<String>) {
        self.set_problem(worker, problem, |shown| {
            let _ = app.emit("inbox-automation-problem", shown);
        });
    }

    /// Keeps `worker`'s problem. If what Settings shows changed, returns it,
    /// and `tell`s it with the lock held, so the two workers' news can't
    /// arrive out of order.
    fn set_problem(
        &self,
        worker: Worker,
        problem: Option<String>,
        tell: impl FnOnce(&Option<String>),
    ) -> Option<Option<String>> {
        let mut problems = self.problems.lock().unwrap();
        let first = |p: &[Option<String>; 2]| p.iter().flatten().next().cloned();
        let before = first(&problems);
        problems[worker as usize] = problem;
        let after = first(&problems);
        let changed = (after != before).then_some(after);
        if let Some(shown) = &changed {
            tell(shown);
        }
        changed
    }

    /// The provider failed: `problem`, unless `worker`'s part of inbox
    /// automation was turned off while it was asked. With `store` held, as
    /// a save holds it to clear the problem, the two come in the order they
    /// happened.
    fn failed(&self, app: &AppHandle, worker: Worker, store: &Store, problem: String) {
        if store
            .automation_settings()
            .is_ok_and(|s| Self::wanted(worker, &s, own_labels(store)))
        {
            self.problem(app, worker, Some(problem));
        }
    }

    /// Whether `worker` has work with `settings`: sorting while anything is
    /// on, as drafts go by its verdicts, or AI puts on labels of the user's
    /// (`own_labels`); drafting while Auto-Drafts is.
    fn wanted(worker: Worker, settings: &AutomationSettings, own_labels: bool) -> bool {
        match worker {
            Worker::Sorting => settings.is_on() || own_labels,
            Worker::Drafting => !settings.draft_accounts.is_empty(),
        }
    }

    fn wake(&self, worker: Worker) -> &Notify {
        match worker {
            Worker::Sorting => &self.sorting,
            Worker::Drafting => &self.drafting,
        }
    }
}

/// Starts the workers, and the cleanup of untouched auto-drafts beside
/// them: asking a slow server about those mustn't hold up new mail.
pub fn start(app: &AppHandle) {
    let cleaner = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            cleanup(&cleaner).await;
            tokio::time::sleep(CLEANUP_EVERY).await;
        }
    });
    for worker in [Worker::Sorting, Worker::Drafting] {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let wait = match worker {
                    Worker::Sorting => sort_round(&app).await,
                    Worker::Drafting => draft_round(&app).await,
                };
                // After the provider failed, new mail doesn't cut the wait short.
                let held = wait == AFTER_FAILING;
                let until = tokio::time::Instant::now() + wait;
                let automation = app.state::<Automation>();
                loop {
                    tokio::select! {
                        _ = automation.wake(worker).notified() => if !held { break },
                        _ = tokio::time::sleep_until(until) => break,
                    }
                }
            }
        });
    }
}

/// New mail came in, or the settings changed: the workers look now.
pub fn wake(app: &AppHandle) {
    let automation = app.state::<Automation>();
    automation.sorting.notify_one();
    automation.drafting.notify_one();
}

/// The user's own labels changed: with none left for AI to put on, there's
/// nothing wrong with doing it (as a save of the settings clears it), and
/// with one more, the worker finds out now whether it can. Call it without
/// holding the store.
pub fn own_labels_changed(app: &AppHandle) {
    let mailbox = app.state::<Mailbox>();
    let automation = app.state::<Automation>();
    {
        let store = mailbox.live.engine.store();
        let settings = store.automation_settings().unwrap_or_default();
        if !Automation::wanted(Worker::Sorting, &settings, own_labels(&store)) {
            automation.problem(app, Worker::Sorting, None);
        }
    }
    automation.sorting.notify_one();
}

/// Whether AI puts any of the user's own labels on mail.
fn own_labels(store: &Store) -> bool {
    store.has_ai_labels().unwrap_or_else(|e| {
        eprintln!("spark-rs: inbox automation: {e}");
        false
    })
}

/// Sorts the mail waiting for it until there's none left. Each label goes
/// on as soon as AI's answer names it (`prompts::VerdictStream`), not when
/// the whole batch is answered. Returns how long to wait before looking
/// again.
async fn sort_round(app: &AppHandle) -> Duration {
    let mailbox = app.state::<Mailbox>();
    if !mailbox.live() {
        return LOOK_EVERY;
    }
    let engine = mailbox.live.engine.clone();
    let automation = app.state::<Automation>();
    // What the last batch was: one that comes back the same wasn't recorded,
    // and isn't sent to AI again until the next round.
    let mut last: Option<Batch> = None;
    // Emails whose bodies couldn't be downloaded this round, and accounts
    // found offline in it, whose others aren't tried (`with_bodies`).
    let mut unready: HashSet<i64> = HashSet::new();
    let mut offline: HashMap<i64, bool> = HashMap::new();
    loop {
        let Some(settings) = saved_settings(&engine) else {
            return LOOK_EVERY;
        };
        let own_labels = own_labels(&engine.store());
        if !Automation::wanted(Worker::Sorting, &settings, own_labels) {
            automation.problem(app, Worker::Sorting, None);
            return LOOK_EVERY;
        }
        // A small, fast model (`AiState::sorting_client`).
        let sorter = app
            .state::<AiState>()
            .sorting_client(settings.sort_model.as_deref(), settings.model.as_deref());
        let (sorter, key) = match sorter {
            Ok(ready) => ready,
            Err(message) => {
                automation.failed(app, Worker::Sorting, &engine.store(), message);
                return LOOK_EVERY;
            }
        };

        let batch = next_batch(&engine.store(), &settings, &automation, &unready);
        let batch = match batch {
            Ok(batch) => batch.filter(|b| !b.ids.is_empty() && last.as_ref() != Some(b)),
            Err(e) => {
                eprintln!("spark-rs: inbox automation: {e}");
                return LOOK_EVERY;
            }
        };
        let Some(mut batch) = batch else {
            automation.problem(app, Worker::Sorting, None);
            return LOOK_EVERY;
        };
        last = Some(batch.clone());
        let fetch = |id| {
            let engine = engine.clone();
            async move { engine.fetch_body(id).await }
        };
        let offline = offline.entry(batch.account).or_default();
        let (ready, filled) = with_bodies(&engine, &batch, &mut unready, offline, fetch).await;
        if filled {
            let _ = app.emit("mailbox-changed", ());
        }
        batch.ids = ready;
        // None of them ready, or their account gone: the next batch.
        let request = match sort_request(&engine.store(), &batch) {
            Ok(Some(request)) if !batch.ids.is_empty() => request,
            Ok(_) => continue,
            Err(e) => {
                eprintln!("spark-rs: inbox automation: {e}");
                return LOOK_EVERY;
            }
        };
        let told = |changed: &[i64], needs_reply: bool| {
            if !changed.is_empty() {
                // Rules may wait for the label.
                crate::rules::labeled(app, &engine, changed);
                let _ = app.emit("mailbox-changed", ());
                mailbox.live.nudge(batch.account);
            }
            if needs_reply {
                automation.drafting.notify_one();
            }
        };
        if let Err(e) = sort_batch(&engine, &sorter, &request, &batch, told).await {
            // The provider can't be reached or refuses the key: nothing
            // is held against the emails, which wait for it.
            let problem = redact(describe(&e), key.as_deref());
            automation.failed(app, Worker::Sorting, &engine.store(), problem);
            return AFTER_FAILING;
        }
        automation.problem(app, Worker::Sorting, None);
    }
}

/// Asks `sorter` about `batch`'s emails and records what it says of each
/// as soon as that part of the answer is in, not when all of it is.
/// `told(changed, needs_reply)` hears of each email recorded: its id if its
/// labels changed, and whether it needs a reply. Only the provider's errors
/// come back; the emails wait for it then.
async fn sort_batch(
    engine: &Engine,
    sorter: &AiClient,
    request: &ChatRequest,
    batch: &Batch,
    told: impl Fn(&[i64], bool),
) -> Result<(), spark_ai::AiError> {
    let push = push_labels(engine, batch.account);
    let record = |id: i64, sorted: &Sorted| {
        // What the user wants now, not when the request went out.
        let settings = saved_settings(engine)?;
        let recorded = batch.record(&mut engine.store(), id, sorted, &settings, push, now_ms());
        recorded
            .inspect_err(|e| eprintln!("spark-rs: inbox automation: {e}"))
            .ok()
    };
    let needs_reply = |sorted: &Sorted| sorted.verdict.is_some_and(|v| v.needs_reply);
    // A declined or failed answer still leaves these standing: each is
    // AI's own word on one email, and the rest are tried again later.
    let mut streamed = prompts::VerdictStream::new(batch.ids.len(), batch.ask());
    let mut recorded = vec![false; batch.ids.len()];
    let answer = complete(sorter, request, |piece| {
        for (i, sorted) in streamed.push(piece) {
            if let Some(changed) = record(batch.ids[i], &sorted) {
                recorded[i] = true;
                told(
                    if changed { &batch.ids[i..=i] } else { &[] },
                    needs_reply(&sorted),
                );
            }
        }
    })
    .await?;
    let verdicts = match answer {
        Some(text) => {
            prompts::read_verdicts(&text, batch.ids.len(), batch.ask()).unwrap_or_else(|e| {
                eprintln!("spark-rs: inbox automation: {e}");
                vec![None; batch.ids.len()]
            })
        }
        // Declined: these emails are tried again later, the rest go on.
        None => vec![None; batch.ids.len()],
    };
    // Those the stream didn't record. One it did stays as it is: a part of
    // it that couldn't be read has failed once, not twice.
    let mut changed = Vec::new();
    let mut reply_due = false;
    for ((&id, sorted), recorded) in batch.ids.iter().zip(verdicts).zip(recorded) {
        let sorted = sorted.unwrap_or_default();
        reply_due |= needs_reply(&sorted);
        if !recorded && record(id, &sorted).unwrap_or(false) {
            changed.push(id);
        }
    }
    told(&changed, reply_due);
    Ok(())
}

/// Writes the replies due, a few at a time, until there are none left.
/// Returns how long to wait before looking again.
async fn draft_round(app: &AppHandle) -> Duration {
    let mailbox = app.state::<Mailbox>();
    if !mailbox.live() {
        return LOOK_EVERY;
    }
    let engine = mailbox.live.engine.clone();
    let automation = app.state::<Automation>();
    // Replies tried this round aren't tried again in it.
    let mut tried: HashSet<i64> = HashSet::new();
    loop {
        let Some(settings) = saved_settings(&engine) else {
            return LOOK_EVERY;
        };
        let due: Vec<i64> = engine
            .store()
            .draft_candidates(&settings, now_ms(), DRAFTS_PER_ROUND + tried.len())
            .unwrap_or_default()
            .into_iter()
            .filter(|id| !tried.contains(id))
            .take(DRAFTS_PER_ROUND)
            .collect();
        if due.is_empty() {
            automation.problem(app, Worker::Drafting, None);
            return LOOK_EVERY;
        }
        let (client, key) = match app
            .state::<AiState>()
            .background_client(settings.model.as_deref())
        {
            Ok(ready) => ready,
            Err(message) => {
                automation.failed(app, Worker::Drafting, &engine.store(), message);
                return LOOK_EVERY;
            }
        };
        for id in due {
            tried.insert(id);
            // Asked again before each request: the user may have turned
            // Auto-Drafts off, or answered, meanwhile.
            let Some(settings) = saved_settings(&engine) else {
                return LOOK_EVERY;
            };
            if !due_now(&engine, &settings, id) {
                continue;
            }
            // Being written on request already.
            if !automation.writing.lock().unwrap().insert(id) {
                continue;
            }
            let result =
                write_draft(app, &engine, &client, key.as_deref(), id, Asked::Worker).await;
            automation.writing.lock().unwrap().remove(&id);
            let store = engine.store();
            let settled = match result {
                Ok(_) | Err(Failed::Nothing | Failed::Unwanted) => store.draft_settled(id),
                // Still due, for when its sender is accepted.
                Err(Failed::Later) => Ok(()),
                Err(Failed::Email(message)) => {
                    eprintln!("spark-rs: inbox automation: no draft for email {id}: {message}");
                    store.draft_failed(id, now_ms())
                }
                Err(Failed::Provider(message)) => {
                    automation.failed(app, Worker::Drafting, &store, message);
                    return AFTER_FAILING;
                }
            };
            if let Err(e) = settled {
                eprintln!("spark-rs: inbox automation: {e}");
            }
        }
        automation.problem(app, Worker::Drafting, None);
    }
}

/// The settings as saved now; `None` (and a log line) if they can't be read.
fn saved_settings(engine: &Engine) -> Option<AutomationSettings> {
    engine
        .store()
        .automation_settings()
        .inspect_err(|e| eprintln!("spark-rs: inbox automation: {e}"))
        .ok()
}

/// The next emails to sort, all of one account, and what to ask of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Batch {
    account: i64,
    ids: Vec<i64>,
    /// Each is to get an Auto-Label, and a reply if it needs one: inbox
    /// automation is on, and hasn't looked at them yet.
    automation: bool,
    /// The user's own labels to ask about, and those of `ids` they're for.
    labels: Vec<AiLabel>,
    for_labels: Vec<i64>,
}

impl Batch {
    fn ask(&self) -> Ask<'_> {
        Ask {
            automation: self.automation,
            labels: &self.labels,
        }
    }

    /// Records what AI said of email `id`, at `now`: of what this asked of
    /// it, a part that's missing failed, and is tried again later. Returns
    /// whether the labels it shows changed.
    fn record(
        &self,
        store: &mut Store,
        id: i64,
        sorted: &Sorted,
        settings: &AutomationSettings,
        push: bool,
        now: i64,
    ) -> spark_store::Result<bool> {
        let mut changed = false;
        if self.for_labels.contains(&id) {
            match &sorted.labels {
                Some(fits) => changed = store.record_labels(id, &self.labels, fits, now)?,
                None => store.record_labels_failed(id, now)?,
            }
        }
        if self.automation {
            match sorted.verdict {
                Some(verdict) => {
                    changed |= store.record_verdict(id, verdict, settings, push, now)?;
                }
                None => store.record_check_failed(id, now)?,
            }
        }
        Ok(changed)
    }
}

/// The next emails to sort, but for those whose bodies couldn't be
/// downloaded this round (`unready`).
fn next_batch(
    store: &Store,
    settings: &AutomationSettings,
    automation: &Automation,
    unready: &HashSet<i64>,
) -> spark_store::Result<Option<Batch>> {
    let candidates: Vec<Candidate> = store
        .automation_candidates(settings, now_ms(), BATCH + unready.len())?
        .into_iter()
        .filter(|c| !unready.contains(&c.id))
        .take(BATCH)
        .collect();
    let Some(first) = candidates.first() else {
        return Ok(None);
    };
    let account = first.account_id;
    let writing = automation.writing.lock().unwrap().clone();
    // Those only the user's labels wait for aren't mixed with the others:
    // nothing else is asked of them.
    let batch: Vec<&Candidate> = candidates
        .iter()
        .filter(|c| c.account_id == account && c.automation == first.automation)
        .filter(|c| !writing.contains(&c.id))
        .collect();
    if user(store, account)?.is_none() {
        return Ok(None);
    }
    let for_labels: Vec<i64> = batch.iter().filter(|c| c.labels).map(|c| c.id).collect();
    Ok(Some(Batch {
        account,
        ids: batch.iter().map(|c| c.id).collect(),
        automation: first.automation,
        labels: store.labels_to_ask(&for_labels)?,
        for_labels,
    }))
}

/// The request to sort `batch`'s emails, `None` if its account is gone.
fn sort_request(store: &Store, batch: &Batch) -> spark_store::Result<Option<ChatRequest>> {
    let Some(user) = user(store, batch.account)? else {
        return Ok(None);
    };
    let mut emails = Vec::new();
    for &id in &batch.ids {
        emails.push(email(store, id)?.unwrap_or_default());
    }
    Ok(Some(prompts::sort_request(&user, &emails, batch.ask())))
}

/// Of `batch`'s emails, those stored without their bodies (the background
/// download's older mail) get them first (`fetch`, `Engine::fetch_body`):
/// sorted by their preview, a request further on could be missed, and what
/// AI says of an email stands. Those that can't be downloaded are left out,
/// unchecked, while the rest go on: offline, they wait for a later round
/// (`unready`), as do the rest of their account's this round, not tried
/// (`offline`, kept from batch to batch); else they're tried again later as
/// when AI couldn't answer (`Batch::record`). Returns those to sort,
/// and whether a body was filled in.
async fn with_bodies<F, Fut>(
    engine: &Engine,
    batch: &Batch,
    unready: &mut HashSet<i64>,
    offline: &mut bool,
    fetch: F,
) -> (Vec<i64>, bool)
where
    F: Fn(i64) -> Fut,
    Fut: Future<Output = Result<bool, spark_mail::Error>>,
{
    let mut ready = Vec::with_capacity(batch.ids.len());
    let mut filled = false;
    for &id in &batch.ids {
        let missing = engine
            .store()
            .content(id)
            .map(|c| c.is_some_and(|c| c.body_missing));
        if !missing.unwrap_or(false) {
            ready.push(id);
            continue;
        }
        if *offline {
            unready.insert(id);
            continue;
        }
        match fetch(id).await {
            Ok(was) => {
                filled |= was;
                ready.push(id);
            }
            Err(e) => {
                unready.insert(id);
                if matches!(e, spark_mail::Error::Network { .. }) {
                    *offline = true;
                    continue;
                }
                eprintln!("spark-rs: inbox automation: email {id} couldn't be downloaded: {e}");
                let settings = AutomationSettings::default();
                let failed = Sorted::default();
                if let Err(e) =
                    batch.record(&mut engine.store(), id, &failed, &settings, false, now_ms())
                {
                    eprintln!("spark-rs: inbox automation: {e}");
                }
            }
        }
    }
    (ready, filled)
}

/// Whether to write the reply due for email `id` now. One no longer wanted
/// is settled; one for later stays due.
fn due_now(engine: &Engine, settings: &AutomationSettings, id: i64) -> bool {
    // Bound first: the store is let go before it's taken again below.
    let wanted = wanted(&engine.store(), settings, id);
    match wanted {
        Ok(Wanted::Yes) => true,
        Ok(Wanted::No) => {
            if let Err(e) = engine.store().draft_settled(id) {
                eprintln!("spark-rs: inbox automation: {e}");
            }
            false
        }
        Ok(Wanted::Later) | Err(_) => false,
    }
}

/// Whether a reply to an email is wanted now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    Yes,
    /// Not yet: its sender waits in the Gatekeeper, and the settings don't
    /// draft for them until they're accepted.
    Later,
    No,
}

/// Whether email `id` gets a reply drafted: it needs one, its account has
/// Auto-Drafts on since before it came, and nothing answers it already.
fn wanted(store: &Store, settings: &AutomationSettings, id: i64) -> spark_store::Result<Wanted> {
    let Some(m) = store.message(id)? else {
        return Ok(Wanted::No);
    };
    let Some(&since) = settings.draft_accounts.get(&m.account_id) else {
        return Ok(Wanted::No);
    };
    if m.state != MessageState::Inbox
        || m.date < since - DRAFT_GRACE_MS
        || store.is_auto_draft_excluded(&m.from_address)?
        || store.conversation_has_draft(id)?
        || store.answered_after(id)?
        || store.written_after(id)?
    {
        return Ok(Wanted::No);
    }
    Ok(if m.screening && !settings.gatekeeper_drafts {
        Wanted::Later
    } else {
        Wanted::Yes
    })
}

/// Who wants a reply written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The worker, for mail that needs one: only while it's still wanted.
    Worker,
    /// The user, with "Auto-Draft a reply": whatever the settings say.
    User,
}

/// Why a draft wasn't written.
#[derive(Debug)]
enum Failed {
    /// The provider can't be used now: nothing else can be written either.
    Provider(String),
    /// Something about this email; it may work another time.
    Email(String),
    /// AI found nothing in the email to reply to.
    Nothing,
    /// By the time it was written, it wasn't wanted: the user answered or
    /// drafted a reply, or turned Auto-Drafts off.
    Unwanted,
    /// By the time it was written, its sender was waiting in the Gatekeeper.
    Later,
}

/// Writes the user's reply to email `id`, saves it in Drafts and keeps its
/// options. Returns the draft's id.
async fn write_draft(
    app: &AppHandle,
    engine: &Arc<Engine>,
    client: &AiClient,
    key: Option<&str>,
    id: i64,
    asked: Asked,
) -> Result<i64, Failed> {
    // Older mail may be stored with only its preview: the reply answers the
    // whole email, downloaded first as for +AI.
    app.state::<Mailbox>()
        .body(app, id)
        .await
        .map_err(Failed::Email)?;
    let email_failed = |e: spark_store::Error| Failed::Email(e.to_string());
    let (request, account_id) = {
        let store = engine.store();
        let message = store
            .message(id)
            .map_err(email_failed)?
            .ok_or_else(|| Failed::Email("That email is gone.".into()))?;
        let account = message.account_id;
        let user = user(&store, account)
            .map_err(email_failed)?
            .ok_or_else(|| Failed::Email("Its account is gone.".into()))?;
        let mut conversation = Vec::new();
        for earlier in store
            .conversation_before(id, EARLIER)
            .map_err(email_failed)?
        {
            if let Some(e) = email(&store, earlier).map_err(email_failed)? {
                conversation.push(e);
            }
        }
        conversation.push(
            email(&store, id)
                .map_err(email_failed)?
                .ok_or_else(|| Failed::Email("That email is gone.".into()))?,
        );
        let instructions: Vec<String> = store
            .draft_instructions()
            .map_err(email_failed)?
            .into_iter()
            .filter(|i: &DraftInstruction| i.account_id.is_none_or(|a| a == account))
            .map(|i| i.text)
            .collect();
        let signed = signature::for_reply(&store, &user.address, id)
            .map_err(email_failed)?
            .is_some();
        let writing = Writing {
            user: &user,
            instructions: &instructions,
            signed,
        };
        (prompts::reply_request(&writing, &conversation), account)
    };
    let answer = complete(client, &request, |_| {})
        .await
        .map_err(|e| Failed::Provider(redact(describe(&e), key)))?
        .ok_or_else(|| Failed::Email("The AI provider declined to write it.".into()))?;
    let options = prompts::read_options(&answer).map_err(Failed::Email)?;
    if options.is_empty() {
        return Err(Failed::Nothing);
    }
    let draft_id = save_draft(engine, id, &options, asked)?;
    let _ = app.emit("mailbox-changed", ());
    app.state::<Mailbox>().live.nudge(account_id);
    Ok(draft_id)
}

/// Saves `options`' first as a reply to email `id`, the way the composer
/// starts one: to Reply-To or the sender, with the signature a reply gets.
/// For the worker, only if it's still wanted, checked as it's saved.
fn save_draft(
    engine: &Engine,
    id: i64,
    options: &[DraftOption],
    asked: Asked,
) -> Result<i64, Failed> {
    let failed = |e: spark_store::Error| Failed::Email(e.to_string());
    let mut store = engine.store();
    if asked == Asked::Worker {
        let settings = store.automation_settings().map_err(failed)?;
        match wanted(&store, &settings, id).map_err(failed)? {
            Wanted::Yes => {}
            Wanted::Later => return Err(Failed::Later),
            Wanted::No => return Err(Failed::Unwanted),
        }
        // No longer due: the user replied while AI was writing, before
        // their reply is here for `wanted` to find.
        if !store.reply_due(id).map_err(failed)? {
            return Err(Failed::Unwanted);
        }
    }
    let message = store
        .message(id)
        .map_err(failed)?
        .ok_or_else(|| Failed::Email("That email is gone.".into()))?;
    let account = store
        .account(message.account_id)
        .map_err(failed)?
        .ok_or_else(|| Failed::Email("Its account is gone.".into()))?;
    let signature = signature::for_reply(&store, &account.email, id).map_err(failed)?;
    let subject = message.subject.trim();
    let draft = Draft {
        account: account.id,
        to: if message.reply_to.is_empty() {
            entry(&message.from_name, &message.from_address)
        } else {
            message.reply_to.join(", ")
        },
        subject: if subject.to_lowercase().starts_with("re:") {
            subject.to_owned()
        } else {
            format!("Re: {subject}")
        },
        body: options[0].body.clone(),
        reply_to: Some(id),
        signature: signature.as_ref().map(|s| s.html.clone()),
        signature_id: signature.as_ref().map(|s| s.id),
        ..Default::default()
    };
    let now = now_ms();
    let draft_id = spark_mail::drafts::save(&mut store, &account, &draft, &[], now)
        .map_err(|e| Failed::Email(e.to_string()))?;
    store
        .add_auto_draft(draft_id, id, options, 0, now)
        .map_err(failed)?;
    Ok(draft_id)
}

/// An address as a To entry, its name quoted if it needs to be.
fn entry(name: &str, address: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(address) {
        address.to_owned()
    } else if name.contains([',', ';', '<', '>', '"', '@', '(', ')', ':']) {
        format!(
            "\"{}\" <{address}>",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        )
    } else {
        format!("{name} <{address}>")
    }
}

/// The answer's text; `None` when the provider declined or said nothing.
/// `request`'s answer, `None` if it was declined or empty. `on_text` hears
/// each piece as it comes, declined answers' too.
async fn complete(
    client: &AiClient,
    request: &ChatRequest,
    on_text: impl FnMut(&str),
) -> Result<Option<String>, spark_ai::AiError> {
    let completion = client.complete(request, on_text).await?;
    Ok(match completion.stop_reason {
        StopReason::Refusal { .. } => None,
        _ if completion.text.trim().is_empty() => None,
        _ => Some(completion.text),
    })
}

/// Gmail and Microsoft accounts keep labels on the server too.
fn push_labels(engine: &Engine, account_id: i64) -> bool {
    matches!(
        engine.store().account(account_id),
        Ok(Some(a)) if a.kind != AccountKind::Imap
    )
}

fn user(store: &Store, account_id: i64) -> spark_store::Result<Option<User>> {
    Ok(store.account(account_id)?.map(|a| User {
        name: Some(a.name.trim().to_owned()).filter(|n| !n.is_empty()),
        address: a.email,
    }))
}

fn email(store: &Store, id: i64) -> spark_store::Result<Option<Email>> {
    let Some(m) = store.message(id)? else {
        return Ok(None);
    };
    let content = store.content(id)?;
    let (to, cc, text, partial) = match content {
        Some(c) => (c.to, c.cc, c.text, c.body_missing),
        None => (m.to.clone(), Vec::new(), m.snippet.clone(), false),
    };
    let mut text = if text.trim().is_empty() {
        m.snippet
    } else {
        text
    };
    // Older mail stored without its body (the background download's) has
    // only its preview until it's opened.
    if partial {
        text.push_str(
            "\n\n[This is only the start: the rest of this older email isn't downloaded yet.]",
        );
    }
    Ok(Some(Email {
        from: m.from_name,
        address: m.from_address,
        to,
        cc,
        date: m.date,
        subject: m.subject,
        kind: match m.category {
            Category::People => None,
            Category::Notifications => Some("automated notification, going by its headers"),
            Category::Newsletters => Some("newsletter or bulk mail, going by its headers"),
        },
        text,
    }))
}

/// Deletes auto-drafts the user hasn't touched for the days Settings says,
/// here and on the server: only those whose server copy is still the one
/// this app put there (`Engine::delete_own_draft`).
async fn cleanup(app: &AppHandle) {
    let mailbox = app.state::<Mailbox>();
    if !mailbox.live() {
        return;
    }
    let engine = mailbox.live.engine.clone();
    let candidates = {
        let store = engine.store();
        let Some(days) = store
            .automation_settings()
            .ok()
            .and_then(|s| s.cleanup_days)
        else {
            return;
        };
        let before = now_ms() - i64::from(days) * 86_400_000;
        store.untouched_auto_drafts(before).unwrap_or_default()
    };
    let mut removed = false;
    for id in candidates {
        // Asked again as it goes: it may have been edited, opened, sent, or
        // the settings changed while the server was asked.
        let may = |store: &Store| {
            let held = app.state::<Editing>().holds(id);
            may_clean(store, id, held, now_ms()).unwrap_or(false)
        };
        match engine.delete_own_draft(id, may).await {
            Ok(OwnDraft::Deleted) => removed = true,
            Ok(OwnDraft::Changed) => {
                if let Err(e) = engine.store().auto_draft_edited(id) {
                    eprintln!("spark-rs: inbox automation: {e}");
                }
            }
            // Not now, or can't tell (offline, gone from the server): next time.
            Ok(OwnDraft::Kept) | Err(_) => {}
        }
    }
    if removed {
        let _ = app.emit("mailbox-changed", ());
    }
}

/// Whether auto-draft `id` may be deleted now (while the store is held for
/// it): cleanup is still on, the draft is older than it keeps them, still
/// untouched, and not open in a composer (`held`), being sent or queued.
fn may_clean(store: &Store, id: i64, held: bool, now: i64) -> spark_store::Result<bool> {
    let Some(days) = store.automation_settings()?.cleanup_days else {
        return Ok(false);
    };
    let Some(draft) = store.auto_draft(id)? else {
        return Ok(false);
    };
    Ok(draft.created_at < now - i64::from(days) * 86_400_000
        && !held
        && !store.draft_reserved(id)?
        && !store.draft_held(id)?
        && store.auto_draft_untouched(id)?)
}

/// The user replied to email `reply_to`: its conversation's To respond
/// label becomes Actioned, as Spark's labels follow the conversation, and
/// its mail isn't sorted or answered by AI (`Store::user_replied`).
pub fn replied(app: &AppHandle, reply_to: i64) {
    let mailbox = app.state::<Mailbox>();
    if !mailbox.live() {
        return;
    }
    let engine = &mailbox.live.engine;
    let Ok(Some(m)) = engine.store().message(reply_to) else {
        return;
    };
    let settings = engine.store().automation_settings().unwrap_or_default();
    let push = push_labels(engine, m.account_id);
    let changed = engine
        .store()
        .user_replied(reply_to, &settings, push, now_ms());
    if let Ok(ids) = changed
        && !ids.is_empty()
    {
        crate::rules::labeled(app, engine, &ids);
        let _ = app.emit("mailbox-changed", ());
    }
}

/// Settings → Inbox Automation as the UI sees it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationView {
    label_accounts: Vec<i64>,
    labels_off: Vec<AutoLabel>,
    draft_accounts: Vec<i64>,
    cleanup_days: Option<u32>,
    gatekeeper_drafts: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort_model: Option<String>,
    /// What sorting uses with no `sort_model`; `None`: drafts' model.
    #[serde(skip_serializing_if = "Option::is_none")]
    sort_default: Option<&'static str>,
    excluded: Vec<String>,
    instructions: Vec<DraftInstruction>,
    /// Why it isn't working, if it isn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
    /// Why mail isn't sorted, if it isn't, which is what keeps the user's
    /// own labels off it too: Settings → Labels shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    sort_problem: Option<String>,
}

/// What the settings page saves: what it leaves out stays as saved, so a
/// page open in another window can't put back what this one changed.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationChange {
    label_accounts: Option<Vec<i64>>,
    labels_off: Option<Vec<AutoLabel>>,
    draft_accounts: Option<Vec<i64>>,
    /// `Some(None)`: no cleanup.
    #[serde(deserialize_with = "present")]
    cleanup_days: Option<Option<u32>>,
    gatekeeper_drafts: Option<bool>,
    /// `Some(None)`: Settings → AI's model.
    #[serde(deserialize_with = "present")]
    model: Option<Option<String>>,
    /// `Some(None)`: the default for sorting (`AutomationView::sort_default`).
    #[serde(deserialize_with = "present")]
    sort_model: Option<Option<String>>,
}

/// A field that's there, `null` too, as `Some`; one left out stays `None`.
fn present<'de, D, T>(field: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(field).map(Some)
}

/// The settings `before`, with `change` made at `now`: accounts just turned
/// on start from then.
fn merged(before: &AutomationSettings, change: AutomationChange, now: i64) -> AutomationSettings {
    let since = |on: &std::collections::BTreeMap<i64, i64>, ids: Option<Vec<i64>>| match ids {
        Some(ids) => ids
            .into_iter()
            .map(|id| (id, on.get(&id).copied().unwrap_or(now)))
            .collect(),
        None => on.clone(),
    };
    AutomationSettings {
        label_accounts: since(&before.label_accounts, change.label_accounts),
        labels_off: change
            .labels_off
            .unwrap_or_else(|| before.labels_off.clone()),
        draft_accounts: since(&before.draft_accounts, change.draft_accounts),
        cleanup_days: change.cleanup_days.unwrap_or(before.cleanup_days),
        gatekeeper_drafts: change.gatekeeper_drafts.unwrap_or(before.gatekeeper_drafts),
        model: chosen(change.model, &before.model),
        sort_model: chosen(change.sort_model, &before.sort_model),
    }
}

/// A model field after a save: as it was if left out, `None` if cleared.
fn chosen(change: Option<Option<String>>, before: &Option<String>) -> Option<String> {
    match change {
        Some(model) => model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()),
        None => before.clone(),
    }
}

fn view(
    store: &Store,
    automation: &Automation,
    sort_default: Option<&'static str>,
) -> Result<AutomationView, String> {
    let settings = store.automation_settings().map_err(text)?;
    let problem = settings.is_on().then(|| automation.shown()).flatten();
    Ok(AutomationView {
        label_accounts: settings.label_accounts.keys().copied().collect(),
        labels_off: settings.labels_off,
        draft_accounts: settings.draft_accounts.keys().copied().collect(),
        cleanup_days: settings.cleanup_days,
        gatekeeper_drafts: settings.gatekeeper_drafts,
        model: settings.model,
        sort_model: settings.sort_model,
        sort_default,
        excluded: store.auto_draft_excluded().map_err(text)?,
        instructions: store.draft_instructions().map_err(text)?,
        problem,
        sort_problem: automation.problems.lock().unwrap()[Worker::Sorting as usize].clone(),
    })
}

fn live(mailbox: &Mailbox) -> Result<(), String> {
    if mailbox.live() {
        Ok(())
    } else {
        Err("Add an account first: inbox automation works on your own mail.".into())
    }
}

#[tauri::command]
pub fn get_inbox_automation(
    mailbox: State<'_, Mailbox>,
    automation: State<'_, Automation>,
    ai: State<'_, AiState>,
) -> Result<AutomationView, String> {
    view(
        &mailbox.live.engine.store(),
        &automation,
        ai.sorting_default(),
    )
}

#[tauri::command]
pub fn save_inbox_automation(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    automation: State<'_, Automation>,
    ai: State<'_, AiState>,
    change: AutomationChange,
) -> Result<AutomationView, String> {
    live(&mailbox)?;
    if change
        .cleanup_days
        .flatten()
        .is_some_and(|d| !(1..=365).contains(&d))
    {
        return Err("Choose between 1 and 365 days.".into());
    }
    let view = {
        let mut store = mailbox.live.engine.store();
        let before = store.automation_settings().map_err(text)?;
        let settings = merged(&before, change, now_ms());
        store.set_automation_settings(&settings).map_err(text)?;
        // A worker whose part is off has nothing wrong: holding off after a
        // failure, it would otherwise leave its problem up until it looks again.
        // Drafting's first: Settings shows sorting's ahead of it, so clearing
        // never brings up one about to be cleared too.
        for worker in [Worker::Drafting, Worker::Sorting] {
            if !Automation::wanted(worker, &settings, own_labels(&store)) {
                automation.problem(&app, worker, None);
            }
        }
        view(&store, &automation, ai.sorting_default())?
    };
    let _ = app.emit("mailbox-changed", ());
    wake(&app);
    Ok(view)
}

/// Shows `label` on an email instead of its own; `None` takes it off.
#[tauri::command]
pub fn set_auto_label(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    id: i64,
    label: Option<AutoLabel>,
) -> Result<(), String> {
    if !mailbox.live() {
        return mailbox.demo.set_auto_label(id, label);
    }
    let engine = &mailbox.live.engine;
    let account = engine
        .store()
        .message(id)
        .map_err(text)?
        .ok_or("That email is gone.")?
        .account_id;
    let push = push_labels(engine, account);
    if engine
        .store()
        .set_auto_label(id, label, push)
        .map_err(text)?
    {
        if label.is_some() {
            crate::rules::labeled(&app, engine, &[id]);
        }
        let _ = app.emit("mailbox-changed", ());
        mailbox.live.nudge(account);
    }
    Ok(())
}

/// Spark's "Auto-Draft a reply": writes a reply to email `id` now, whatever
/// the settings say. Returns the draft's id.
#[tauri::command]
pub async fn auto_draft_reply(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    automation: State<'_, Automation>,
    id: i64,
) -> Result<i64, String> {
    live(&mailbox)?;
    let engine = mailbox.live.engine.clone();
    if let Some(draft) = engine.store().auto_draft_for(id).map_err(text)? {
        return Ok(draft.draft_id);
    }
    let model = engine.store().automation_settings().map_err(text)?.model;
    let (client, key) = app.state::<AiState>().background_client(model.as_deref())?;
    if !automation.writing.lock().unwrap().insert(id) {
        return Err("A reply to this email is being written already.".into());
    }
    let _ = app.emit("auto-draft-writing", WritingEvent { id, writing: true });
    let result = write_draft(&app, &engine, &client, key.as_deref(), id, Asked::User).await;
    automation.writing.lock().unwrap().remove(&id);
    let _ = app.emit("auto-draft-writing", WritingEvent { id, writing: false });
    match result {
        Ok(draft) => {
            // Written: the worker has none left to write for it.
            let _ = engine.store().draft_settled(id);
            Ok(draft)
        }
        Err(Failed::Provider(message) | Failed::Email(message)) => Err(message),
        Err(Failed::Nothing | Failed::Unwanted | Failed::Later) => Err(NOTHING_TO_DRAFT.into()),
    }
}

/// `auto-draft-writing`: a reply to email `id` is being written, or done.
#[derive(Clone, Serialize)]
struct WritingEvent {
    id: i64,
    writing: bool,
}

/// The options an auto-draft was written with, for the picker.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoDraftView {
    message_id: i64,
    options: Vec<DraftOption>,
    chosen: usize,
}

#[tauri::command]
pub fn get_auto_draft(
    mailbox: State<'_, Mailbox>,
    id: i64,
) -> Result<Option<AutoDraftView>, String> {
    if !mailbox.live() {
        return Ok(
            crate::demo::auto_draft(id).map(|(message_id, options)| AutoDraftView {
                message_id,
                options,
                chosen: 0,
            }),
        );
    }
    Ok(mailbox
        .live
        .engine
        .store()
        .auto_draft(id)
        .map_err(text)?
        .map(|d| AutoDraftView {
            message_id: d.message_id,
            options: d.options,
            chosen: d.chosen,
        }))
}

/// The auto-draft says option `index` now. Refused once the draft was
/// edited, or while a composer has it open, as that would lose what the
/// user wrote; its files stay as they were.
#[tauri::command]
pub async fn choose_auto_draft_option(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    editing: State<'_, Editing>,
    id: i64,
    index: usize,
) -> Result<(), String> {
    live(&mailbox)?;
    if editing.holds(id) {
        return Err("This draft is open in the composer: pick a reply there.".into());
    }
    let engine = mailbox.live.engine.clone();
    let auto = engine
        .store()
        .auto_draft(id)
        .map_err(text)?
        .ok_or("That draft is gone.")?;
    let option = auto
        .options
        .get(index)
        .ok_or("That draft has no such option.")?;
    // Every save changes it: one made while the draft is read below (a
    // composer adding a file, say) means what's read is out of date.
    let read_at = engine.store().draft_saved_at(id).map_err(text)?;
    let mut draft = crate::mailbox::open_live(&engine, id).await?;
    draft.body = option.body.clone();
    draft.body_html = None;
    draft.draft_id = Some(id);
    let account = draft.account;
    let windows = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::mailbox::save_saved_draft_if(
            &engine,
            &draft,
            |store| may_pick(store, id, read_at, windows.state::<Editing>().holds(id)),
            |store, _| store.auto_draft_chosen(id, index).map(|_| ()).map_err(text),
        )
    })
    .await
    .map_err(text)??;
    let _ = app.emit("mailbox-changed", ());
    mailbox.live.nudge(account);
    Ok(())
}

/// Whether auto-draft `id`, read when it was last saved at `read_at`, may
/// say another option now (while the store is held for the save): not while
/// it's being sent or queued to send, open in a composer (`held`), once
/// edited, or if it was saved again since it was read.
fn may_pick(store: &Store, id: i64, read_at: Option<i64>, held: bool) -> Result<(), String> {
    if store.draft_reserved(id).map_err(text)? || store.draft_held(id).map_err(text)? {
        Err("This draft is being sent.".into())
    } else if held {
        Err("This draft is open in the composer: pick a reply there.".into())
    } else if !store.auto_draft_untouched(id).map_err(text)? {
        Err("This draft was edited, so its other replies are gone.".into())
    } else if store.draft_saved_at(id).map_err(text)? != read_at {
        Err("This draft changed just now. Try again.".into())
    } else {
        Ok(())
    }
}

/// Leaves a sender's mail alone (`excluded`), or no longer does.
#[tauri::command]
pub fn set_auto_draft_excluded(
    mailbox: State<'_, Mailbox>,
    address: String,
    excluded: bool,
) -> Result<Vec<String>, String> {
    live(&mailbox)?;
    let store = mailbox.live.engine.store();
    store
        .set_auto_draft_excluded(&address, excluded)
        .map_err(text)?;
    store.auto_draft_excluded().map_err(text)
}

#[tauri::command]
pub fn add_draft_instruction(
    mailbox: State<'_, Mailbox>,
    text: String,
    account: Option<i64>,
) -> Result<Vec<DraftInstruction>, String> {
    live(&mailbox)?;
    let store = mailbox.live.engine.store();
    store
        .add_draft_instruction(&text, account)
        .map_err(crate::mailbox::text)?;
    store.draft_instructions().map_err(crate::mailbox::text)
}

#[tauri::command]
pub fn remove_draft_instruction(
    mailbox: State<'_, Mailbox>,
    id: i64,
) -> Result<Vec<DraftInstruction>, String> {
    live(&mailbox)?;
    let store = mailbox.live.engine.store();
    store.remove_draft_instruction(id).map_err(text)?;
    store.draft_instructions().map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoSecrets;

    impl spark_mail::Secrets for NoSecrets {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn replies_go_to_a_quoted_name_when_it_needs_quoting() {
        assert_eq!(
            entry("Dana Whitfield", "dana@x.com"),
            "Dana Whitfield <dana@x.com>"
        );
        assert_eq!(
            entry("Whitfield, Dana", "dana@x.com"),
            "\"Whitfield, Dana\" <dana@x.com>"
        );
        assert_eq!(entry("", "dana@x.com"), "dana@x.com");
        assert_eq!(entry("dana@x.com", "dana@x.com"), "dana@x.com");
        for to in [
            entry("Whitfield, Dana", "dana@x.com"),
            entry("A \"B\" C", "c@x.com"),
        ] {
            assert_eq!(spark_mail::draft::recipients(&to).unwrap().len(), 1, "{to}");
        }
    }

    #[test]
    fn the_default_view_is_off() {
        let store = Store::open_in_memory().unwrap();
        let view = view(&store, &Automation::new(), None).unwrap();
        assert!(view.label_accounts.is_empty() && view.draft_accounts.is_empty());
        assert_eq!(view.cleanup_days, Some(7));
        assert_eq!(view.problem, None);
    }

    /// An engine whose Gmail account has a Drafts folder and one inbox
    /// email from Dana, which it returns too.
    fn one_email() -> (Engine, i64, i64) {
        use spark_store::{Added, FolderRole, Incoming, NewAccount, RemoteFolder};
        let mut store = Store::open_in_memory().unwrap();
        let account = store
            .add_account(&NewAccount {
                kind: AccountKind::Gmail,
                email: "me@example.com",
                name: "Me",
                label: "Personal",
                config: "{}",
            })
            .unwrap();
        store
            .replace_folders(
                account.id,
                &[RemoteFolder {
                    remote_id: "[Gmail]/Drafts".into(),
                    parent: None,
                    name: "Drafts".into(),
                    role: Some(FolderRole::Drafts),
                    selectable: true,
                }],
            )
            .unwrap();
        let Added::New(id) = store
            .add_incoming(
                &Incoming {
                    account_id: account.id,
                    mailbox: Some("INBOX".into()),
                    uid: Some(1),
                    message_id: Some("<1@x.com>".into()),
                    from_name: "Whitfield, Dana".into(),
                    from_address: "dana@x.com".into(),
                    subject: "Lunch".into(),
                    date: now_ms(),
                    ..Default::default()
                },
                false,
            )
            .unwrap()
        else {
            panic!("new");
        };
        let engine = Engine::new(Arc::new(Mutex::new(store)), Arc::new(NoSecrets));
        (engine, account.id, id)
    }

    /// One streamed Anthropic answer to a sort request: `first`'s text,
    /// then, once `go` is sent, `rest`'s. Returns the base URL.
    async fn answer_in_two(
        first: &str,
        rest: &str,
        go: tokio::sync::oneshot::Receiver<()>,
    ) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let event = |json: serde_json::Value| format!("event: x\ndata: {json}\n\n");
        let text = |t: &str| {
            event(
                serde_json::json!({ "type": "content_block_delta", "index": 0,
                "delta": { "type": "text_delta", "text": t } }),
            )
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}{}",
            event(serde_json::json!({ "type": "message_start",
                "message": { "model": "claude-haiku-5-5", "usage": { "input_tokens": 1 } } })),
            text(first)
        );
        let tail = format!(
            "{}{}",
            text(rest),
            event(serde_json::json!({ "type": "message_delta",
                "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 1 } }))
        );
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            // The request: headers, then the body its length says.
            let mut request = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some(end) = text.find("\r\n\r\n") {
                    let length: usize = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.flush().await.unwrap();
            let _ = go.await;
            socket.write_all(tail.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        });
        url
    }

    #[tokio::test]
    async fn a_label_goes_on_before_the_rest_of_the_answer_is_in() {
        use spark_store::{Added, Incoming};
        let (engine, account, first) = one_email();
        let Added::New(second) = engine
            .store()
            .add_incoming(
                &Incoming {
                    account_id: account,
                    mailbox: Some("INBOX".into()),
                    uid: Some(2),
                    message_id: Some("<2@x.com>".into()),
                    from_address: "news@x.com".into(),
                    subject: "Weekly digest".into(),
                    date: now_ms(),
                    ..Default::default()
                },
                false,
            )
            .unwrap()
        else {
            panic!("new");
        };
        let settings = AutomationSettings {
            label_accounts: [(account, now_ms())].into(),
            ..Default::default()
        };
        engine.store().set_automation_settings(&settings).unwrap();
        let (go, wait) = tokio::sync::oneshot::channel();
        let url = answer_in_two(
            r#"[{"id": 1, "label": "toRespond", "needsReply": true}, {"id": 2, "lab"#,
            r#"el": "news", "needsReply": false}]"#,
            wait,
        )
        .await;
        let sorter = AiClient::new(
            spark_ai::ProviderConfig {
                base_url: url,
                ..spark_ai::ProviderConfig::anthropic()
            },
            Some("key".into()),
        )
        .unwrap();
        let batch = Batch {
            account,
            ids: vec![first, second],
            automation: true,
            ..Default::default()
        };
        let request = sort_request(&engine.store(), &batch).unwrap().unwrap();
        // The answer stops after the first email's verdict until its label
        // is on: were labels put on only at the end, this would never end.
        let go = Mutex::new(Some(go));
        let heard = Mutex::new(Vec::new());
        let told = |changed: &[i64], needs_reply: bool| {
            heard.lock().unwrap().push((changed.to_vec(), needs_reply));
            if engine.store().auto_label(first).unwrap() == Some(AutoLabel::ToRespond)
                && let Some(go) = go.lock().unwrap().take()
            {
                assert_eq!(engine.store().verdict(second).unwrap(), None);
                let _ = go.send(());
            }
        };
        tokio::time::timeout(
            Duration::from_secs(10),
            sort_batch(&engine, &sorter, &request, &batch, told),
        )
        .await
        .expect("the first label went on while the answer was held")
        .unwrap();
        let store = engine.store();
        assert_eq!(store.auto_label(first).unwrap(), Some(AutoLabel::ToRespond));
        assert_eq!(store.auto_label(second).unwrap(), Some(AutoLabel::News));
        // Each as its object came in.
        assert_eq!(
            heard.into_inner().unwrap()[..2],
            [(vec![first], true), (vec![second], false)]
        );
    }

    /// An engine with an email and a label AI puts on mail, made before it
    /// came: the engine, account, email and label.
    fn one_email_and_a_label() -> (Engine, i64, i64, i64) {
        let (engine, account, id) = one_email();
        let label = spark_store::LabelDraft {
            name: "PO".into(),
            color: "#3366ff".into(),
            description: "Purchase orders".into(),
            ai: true,
        };
        let mut store = engine.store();
        let before = now_ms() - 60_000;
        let label = store.save_label(None, &label, before).unwrap().label.id;
        drop(store);
        (engine, account, id, label)
    }

    /// Sorts `batch` with `answer`; returns what was told of.
    async fn sorted_with(engine: &Engine, batch: &Batch, answer: &str) -> Vec<(Vec<i64>, bool)> {
        let (go, wait) = tokio::sync::oneshot::channel();
        let _ = go.send(());
        let sorter = AiClient::new(
            spark_ai::ProviderConfig {
                base_url: answer_in_two(answer, "", wait).await,
                ..spark_ai::ProviderConfig::anthropic()
            },
            Some("key".into()),
        )
        .unwrap();
        let request = sort_request(&engine.store(), batch).unwrap().unwrap();
        let heard = Mutex::new(Vec::new());
        let told = |changed: &[i64], needs_reply: bool| {
            // Rules run from here, and take the store.
            assert_eq!(engine.store().labels().unwrap().len(), 1);
            if !changed.is_empty() || needs_reply {
                heard.lock().unwrap().push((changed.to_vec(), needs_reply));
            }
        };
        sort_batch(engine, &sorter, &request, batch, told)
            .await
            .unwrap();
        heard.into_inner().unwrap()
    }

    fn next(engine: &Engine) -> Option<Batch> {
        let store = engine.store();
        let settings = store.automation_settings().unwrap();
        next_batch(&store, &settings, &Automation::new(), &HashSet::new()).unwrap()
    }

    #[tokio::test]
    async fn the_users_labels_go_on_with_inbox_automation_off() {
        let (engine, account, id, label) = one_email_and_a_label();
        let batch = next(&engine).unwrap();
        assert_eq!((&batch.ids, &batch.for_labels), (&vec![id], &vec![id]));
        assert!(!batch.automation);
        // It answers more than it was asked: none of that is used.
        let answer = r#"[{"id": 1, "label": "toRespond", "needsReply": true, "labels": [1]}]"#;
        let heard = sorted_with(&engine, &batch, answer).await;
        assert_eq!(heard, [(vec![id], false)]);
        let store = engine.store();
        assert_eq!(store.message(id).unwrap().unwrap().labels, [label]);
        assert_eq!(store.auto_label(id).unwrap(), None);
        assert_eq!(store.verdict(id).unwrap(), None);
        assert!(!store.reply_due(id).unwrap());
        assert_eq!(store.label_pushes(account).unwrap().len(), 1);
        drop(store);
        assert_eq!(next(&engine), None);
    }

    #[tokio::test]
    async fn one_answer_gives_both_kinds_of_label_and_a_bad_part_loses_only_itself() {
        let (engine, account, id, label) = one_email_and_a_label();
        let settings = AutomationSettings {
            label_accounts: [(account, now_ms())].into(),
            ..Default::default()
        };
        engine.store().set_automation_settings(&settings).unwrap();
        let batch = next(&engine).unwrap();
        assert!(batch.automation && batch.for_labels == [id]);
        let answer = r#"[{"id": 1, "label": "fyi", "needsReply": false, "labels": {"PO": 1}}]"#;
        let heard = sorted_with(&engine, &batch, answer).await;
        assert_eq!(heard, [(vec![id], false)]);
        assert_eq!(engine.store().auto_label(id).unwrap(), Some(AutoLabel::Fyi));
        assert!(
            engine
                .store()
                .message(id)
                .unwrap()
                .unwrap()
                .labels
                .is_empty()
        );
        // The labels wait to be tried again, alone, having failed once
        // though the answer is read twice (as it streams, and whole).
        assert_eq!(next(&engine), None);
        let in_a_while = now_ms() + 6 * 60_000;
        let again = engine
            .store()
            .automation_candidates(&settings, in_a_while, 10)
            .unwrap();
        assert_eq!(
            again,
            [Candidate {
                id,
                account_id: account,
                automation: false,
                labels: true
            }]
        );
        let batch = Batch {
            automation: false,
            ..batch
        };
        let heard = sorted_with(&engine, &batch, r#"[{"id": 1, "labels": ["po"]}]"#).await;
        assert_eq!(heard, [(vec![id], false)]);
        let store = engine.store();
        assert_eq!(store.message(id).unwrap().unwrap().labels, [label]);
        assert_eq!(store.auto_label(id).unwrap(), Some(AutoLabel::Fyi));
    }

    #[test]
    fn mail_stored_without_its_body_is_told_to_be_only_its_start() {
        use spark_store::{Added, Body, Incoming};
        let (engine, account, whole) = one_email();
        let mut store = engine.store();
        let Added::New(older) = store
            .add_incoming(
                &Incoming {
                    account_id: account,
                    mailbox: Some("INBOX".into()),
                    uid: Some(2),
                    message_id: Some("<2@x.com>".into()),
                    from_address: "dana@x.com".into(),
                    subject: "Budget".into(),
                    snippet: "The figures for May".into(),
                    text: "The figures for May".into(),
                    body: Body::Missing,
                    ..Default::default()
                },
                false,
            )
            .unwrap()
        else {
            panic!("new");
        };
        let older = email(&store, older).unwrap().unwrap();
        assert!(older.text.starts_with("The figures for May"));
        assert!(older.text.contains("only the start"), "{}", older.text);
        let whole = email(&store, whole).unwrap().unwrap();
        assert!(!whole.text.contains("only the start"), "{}", whole.text);
    }

    #[tokio::test]
    async fn mail_stored_without_its_body_gets_it_before_ai_sorts_it() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

        use spark_store::{Added, Body, Incoming};
        let (engine, account, whole) = one_email();
        let head = |uid: u32| Incoming {
            account_id: account,
            mailbox: Some("INBOX".into()),
            uid: Some(uid),
            message_id: Some(format!("<{uid}@x.com>")),
            from_address: "dana@x.com".into(),
            subject: format!("Budget {uid}"),
            snippet: "The figures for May".into(),
            text: "The figures for May".into(),
            date: now_ms() - i64::from(uid) * 1000,
            body: Body::Missing,
            ..Default::default()
        };
        let older: Vec<i64> = (2..5)
            .map(
                |uid| match engine.store().add_incoming(&head(uid), false).unwrap() {
                    Added::New(id) => id,
                    Added::Known(_) => panic!("new"),
                },
            )
            .collect();
        let (a, b, c) = (older[0], older[1], older[2]);
        let asked = AtomicUsize::new(0);

        // Offline: those without their bodies wait for a later round, with
        // nothing held against them, and the first failure stops the asking.
        let mut unready = HashSet::new();
        let offline = |_| {
            asked.fetch_add(1, SeqCst);
            async {
                Err(spark_mail::Error::Network {
                    host: "imap.x.com".into(),
                    detail: "offline".into(),
                })
            }
        };
        let mut cut_off = false;
        let of = |ids: &[i64]| Batch {
            account,
            ids: ids.to_vec(),
            automation: true,
            ..Default::default()
        };
        let (ready, filled) = with_bodies(
            &engine,
            &of(&[whole, a, b]),
            &mut unready,
            &mut cut_off,
            offline,
        )
        .await;
        assert_eq!((ready, filled), (vec![whole], false));
        assert_eq!(unready, HashSet::from([a, b]));
        assert_eq!(asked.load(SeqCst), 1);
        // The round's next batch of the account's doesn't try again.
        let (ready, _) = with_bodies(&engine, &of(&[c]), &mut unready, &mut cut_off, offline).await;
        assert!(ready.is_empty());
        assert_eq!(unready, HashSet::from([a, b, c]));
        assert_eq!(asked.load(SeqCst), 1);
        let settings = AutomationSettings {
            label_accounts: [(account, now_ms())].into(),
            ..Default::default()
        };
        let candidates = |engine: &Engine| -> HashSet<i64> {
            let store = engine.store();
            let found = store
                .automation_candidates(&settings, now_ms(), 10)
                .unwrap();
            found.into_iter().map(|c| c.id).collect()
        };
        assert_eq!(candidates(&engine), HashSet::from([whole, a, b, c]));

        // One the server can't give is tried again later, as when AI can't
        // answer; the rest are downloaded, and sorted whole.
        let mut unready = HashSet::new();
        let fetch = |id| {
            let engine = &engine;
            let whole = Incoming {
                text: "The figures for May, and a question for you.".into(),
                body: Body::Whole,
                ..head(if id == b { 3 } else { 4 })
            };
            async move {
                if id == a {
                    return Err(spark_mail::Error::Gone);
                }
                Ok(engine.store().fill_in_body(id, &whole).unwrap() == Some(true))
            }
        };
        let (ready, filled) = with_bodies(
            &engine,
            &of(&[whole, a, b, c]),
            &mut unready,
            &mut false,
            fetch,
        )
        .await;
        assert_eq!((ready, filled), (vec![whole, b, c], true));
        assert_eq!(unready, HashSet::from([a]));
        assert_eq!(candidates(&engine), HashSet::from([whole, b, c]));
        let batch = Batch {
            account,
            ids: vec![b],
            automation: true,
            ..Default::default()
        };
        let request = sort_request(&engine.store(), &batch).unwrap().unwrap();
        let asked = serde_json::to_string(&request.messages).unwrap();
        assert!(asked.contains("a question for you"), "{asked}");
        assert!(!asked.contains("only the start"), "{asked}");
    }

    fn options() -> Vec<DraftOption> {
        vec![
            DraftOption {
                title: "Accept".into(),
                body: "Tuesday works.".into(),
            },
            DraftOption {
                title: "Decline".into(),
                body: "I can't make it.".into(),
            },
        ]
    }

    #[test]
    fn a_reply_draft_is_saved_with_its_options() {
        let (engine, _, id) = one_email();
        let Ok(draft_id) = save_draft(&engine, id, &options(), Asked::User) else {
            panic!("saved");
        };
        let draft = engine.open_draft(draft_id).unwrap().unwrap();
        assert_eq!(draft.to, "\"Whitfield, Dana\" <dana@x.com>");
        assert_eq!(draft.subject, "Re: Lunch");
        assert_eq!(draft.body, "Tuesday works.");
        let store = engine.store();
        assert_eq!(
            store.message(id).unwrap().unwrap().auto_draft,
            Some(draft_id)
        );
        assert_eq!(
            store.auto_draft(draft_id).unwrap().unwrap().options,
            options()
        );
        assert!(store.conversation_has_draft(id).unwrap());
    }

    #[test]
    fn another_option_is_picked_only_over_the_draft_as_it_was_read() {
        let (engine, _, id) = one_email();
        let Ok(draft_id) = save_draft(&engine, id, &options(), Asked::User) else {
            panic!("saved");
        };
        let read_at = engine.store().draft_saved_at(draft_id).unwrap();
        assert!(read_at.is_some());
        assert_eq!(may_pick(&engine.store(), draft_id, read_at, false), Ok(()));
        // A composer has it open.
        assert!(may_pick(&engine.store(), draft_id, read_at, true).is_err());
        // Saved again since it was read (a file added, the text the same).
        std::thread::sleep(std::time::Duration::from_millis(2));
        let mut again = engine.open_draft(draft_id).unwrap().unwrap();
        again.draft_id = Some(draft_id);
        {
            let mut store = engine.store();
            let account = store.account(again.account).unwrap().unwrap();
            spark_mail::drafts::save(&mut store, &account, &again, &[], now_ms()).unwrap();
        }
        assert!(may_pick(&engine.store(), draft_id, read_at, false).is_err());
    }

    #[test]
    fn a_reply_for_a_new_sender_waits_for_them() {
        let (engine, account, known) = one_email();
        let settings = AutomationSettings {
            draft_accounts: [(account, now_ms() - 60_000)].into(),
            ..Default::default()
        };
        engine.store().set_automation_settings(&settings).unwrap();
        assert_eq!(
            wanted(&engine.store(), &settings, known).unwrap(),
            Wanted::Yes
        );
        // Someone new, waiting in the Gatekeeper.
        let added = engine
            .store()
            .add_incoming(
                &spark_store::Incoming {
                    account_id: account,
                    mailbox: Some("INBOX".into()),
                    uid: Some(2),
                    message_id: Some("<2@new.example>".into()),
                    from_address: "someone@new.example".into(),
                    subject: "Hello".into(),
                    date: now_ms(),
                    ..Default::default()
                },
                true,
            )
            .unwrap();
        let spark_store::Added::New(id) = added else {
            panic!("new");
        };
        assert!(engine.store().message(id).unwrap().unwrap().screening);
        assert_eq!(
            wanted(&engine.store(), &settings, id).unwrap(),
            Wanted::Later
        );
        assert!(matches!(
            save_draft(&engine, id, &options(), Asked::Worker),
            Err(Failed::Later)
        ));
        let for_new_senders = AutomationSettings {
            gatekeeper_drafts: true,
            ..settings
        };
        assert_eq!(
            wanted(&engine.store(), &for_new_senders, id).unwrap(),
            Wanted::Yes
        );
    }

    #[test]
    fn cleanup_asks_again_before_deleting() {
        let (engine, account, id) = one_email();
        let Ok(draft_id) = save_draft(&engine, id, &options(), Asked::User) else {
            panic!("saved");
        };
        let day = 86_400_000;
        let later = now_ms() + 8 * day;
        let mut store = engine.store();
        let settings = AutomationSettings {
            draft_accounts: [(account, now_ms())].into(),
            cleanup_days: Some(7),
            ..Default::default()
        };
        store.set_automation_settings(&settings).unwrap();
        assert!(may_clean(&store, draft_id, false, later).unwrap());
        // Open in a composer meanwhile.
        assert!(!may_clean(&store, draft_id, true, later).unwrap());
        // Kept longer, or not cleaned up any more, meanwhile.
        let longer = AutomationSettings {
            cleanup_days: Some(30),
            ..settings.clone()
        };
        store.set_automation_settings(&longer).unwrap();
        assert!(!may_clean(&store, draft_id, false, later).unwrap());
        let never = AutomationSettings {
            cleanup_days: None,
            ..settings.clone()
        };
        store.set_automation_settings(&never).unwrap();
        assert!(!may_clean(&store, draft_id, false, later).unwrap());
        // Queued to be sent meanwhile.
        store.set_automation_settings(&settings).unwrap();
        let outbox = store.queue_send(account, "{}", later, &[]).unwrap();
        store.hold_draft_for_send(outbox, draft_id).unwrap();
        assert!(!may_clean(&store, draft_id, false, later).unwrap());
        assert!(
            may_pick(
                &store,
                draft_id,
                store.draft_saved_at(draft_id).unwrap(),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_reply_no_longer_wanted_is_settled_without_locking_up() {
        let (engine, account, id) = one_email();
        let settings = AutomationSettings {
            draft_accounts: [(account, now_ms() - 60_000)].into(),
            ..Default::default()
        };
        {
            let mut store = engine.store();
            store.set_automation_settings(&settings).unwrap();
            let respond = spark_store::Verdict {
                label: None,
                needs_reply: true,
            };
            store
                .record_verdict(id, respond, &settings, false, now_ms())
                .unwrap();
            store.set_auto_draft_excluded("dana@x.com", true).unwrap();
        }
        let engine = Arc::new(engine);
        let (done, finished) = std::sync::mpsc::channel();
        let running = engine.clone();
        let asked = settings.clone();
        std::thread::spawn(move || {
            let _ = done.send(due_now(&running, &asked, id));
        });
        let due = finished
            .recv_timeout(Duration::from_secs(5))
            .expect("the store stays free");
        assert!(!due);
        assert!(
            engine
                .store()
                .draft_candidates(&settings, now_ms(), 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_reply_is_for_the_newest_email_of_a_conversation() {
        let (engine, account, request) = one_email();
        let settings = AutomationSettings {
            draft_accounts: [(account, now_ms() - 60_000)].into(),
            ..Default::default()
        };
        assert_eq!(
            wanted(&engine.store(), &settings, request).unwrap(),
            Wanted::Yes
        );
        // "Never mind, sorted it": the request's reply isn't wanted now; the
        // newer email's is up to what AI says of it.
        let message = engine.store().message(request).unwrap().unwrap();
        let added = engine
            .store()
            .add_incoming(
                &spark_store::Incoming {
                    account_id: account,
                    mailbox: Some("INBOX".into()),
                    uid: Some(2),
                    message_id: Some("<2@x.com>".into()),
                    in_reply_to: Some("<1@x.com>".into()),
                    from_address: message.from_address.clone(),
                    subject: format!("Re: {}", message.subject),
                    date: message.date + 1000,
                    ..Default::default()
                },
                false,
            )
            .unwrap();
        let spark_store::Added::New(never_mind) = added else {
            panic!("new");
        };
        assert_eq!(
            engine
                .store()
                .message(never_mind)
                .unwrap()
                .unwrap()
                .conversation,
            message.conversation
        );
        assert_eq!(
            wanted(&engine.store(), &settings, request).unwrap(),
            Wanted::No
        );
        assert_eq!(
            wanted(&engine.store(), &settings, never_mind).unwrap(),
            Wanted::Yes
        );
    }

    #[test]
    fn settings_shows_a_problem_until_the_worker_that_had_it_works_again() {
        let automation = Automation::new();
        let no_key = || Some("Add your API key.".to_owned());
        assert_eq!(
            automation.set_problem(Worker::Drafting, no_key(), |_| {}),
            Some(no_key())
        );
        // Sorting finding nothing wrong doesn't clear what drafting found.
        assert_eq!(automation.set_problem(Worker::Sorting, None, |_| {}), None);
        assert_eq!(automation.shown(), no_key());
        assert_eq!(
            automation.set_problem(Worker::Sorting, no_key(), |_| {}),
            None
        );
        assert_eq!(automation.set_problem(Worker::Drafting, None, |_| {}), None);
        assert_eq!(
            automation.set_problem(Worker::Sorting, None, |_| {}),
            Some(None)
        );
        assert_eq!(automation.shown(), None);
        // Labels on, drafts off: only sorting has anything to be wrong with.
        let labels_only = AutomationSettings {
            label_accounts: [(1, 0)].into(),
            ..Default::default()
        };
        assert!(Automation::wanted(Worker::Sorting, &labels_only, false));
        assert!(!Automation::wanted(Worker::Drafting, &labels_only, false));
        // The user's own labels need sorting by themselves, and only that.
        let off = AutomationSettings::default();
        assert!(!Automation::wanted(Worker::Sorting, &off, false));
        assert!(Automation::wanted(Worker::Sorting, &off, true));
        assert!(!Automation::wanted(Worker::Drafting, &off, true));
    }

    #[test]
    fn a_save_changes_only_what_it_says() {
        let before = AutomationSettings {
            label_accounts: [(1, 100), (2, 200)].into(),
            draft_accounts: [(1, 100)].into(),
            cleanup_days: Some(7),
            model: Some("small".into()),
            ..Default::default()
        };
        let change = |json: &str| serde_json::from_str::<AutomationChange>(json).unwrap();
        // A label turned off in a page that still shows account 2 off,
        // after it was turned on in another window: account 2 stays on.
        let after = merged(&before, change(r#"{"labelsOff":["fyi"]}"#), 900);
        assert_eq!(after.labels_off, [AutoLabel::Fyi]);
        assert_eq!(after.label_accounts, before.label_accounts);
        assert_eq!(after.draft_accounts, before.draft_accounts);
        assert_eq!(
            (after.cleanup_days, after.model.as_deref()),
            (Some(7), Some("small"))
        );
        // Accounts said keep when they came on; a new one starts now.
        let after = merged(&before, change(r#"{"labelAccounts":[2,3]}"#), 900);
        assert_eq!(after.label_accounts, [(2, 200), (3, 900)].into());
        // `null` clears what's optional; left out, it stays.
        let after = merged(&before, change(r#"{"cleanupDays":null,"model":null}"#), 900);
        assert_eq!((after.cleanup_days, after.model), (None, None));
        let after = merged(&before, change(r#"{"model":"  big "}"#), 900);
        assert_eq!(after.model.as_deref(), Some("big"));
        assert_eq!(after.cleanup_days, Some(7));
        // The sorting model is its own: saving one leaves drafts' alone.
        let after = merged(&before, change(r#"{"sortModel":" fast "}"#), 900);
        assert_eq!(
            (after.sort_model.as_deref(), after.model.as_deref()),
            (Some("fast"), Some("small"))
        );
        let after = merged(&after, change(r#"{"sortModel":null}"#), 900);
        assert_eq!(
            (after.sort_model, after.model.as_deref()),
            (None, Some("small"))
        );
    }

    #[test]
    fn a_reply_the_user_sent_while_ai_wrote_drops_the_draft() {
        let respond = spark_store::Verdict {
            label: Some(AutoLabel::ToRespond),
            needs_reply: true,
        };
        for replied in [false, true] {
            let (engine, account, id) = one_email();
            let settings = AutomationSettings {
                draft_accounts: [(account, now_ms() - 60_000)].into(),
                ..Default::default()
            };
            engine.store().set_automation_settings(&settings).unwrap();
            engine
                .store()
                .record_verdict(id, respond, &settings, false, now_ms())
                .unwrap();
            // AI is writing when the user's own reply goes out, which Sent
            // brings here only later.
            if replied {
                engine
                    .store()
                    .user_replied(id, &settings, false, now_ms())
                    .unwrap();
            }
            let saved = save_draft(&engine, id, &options(), Asked::Worker);
            if replied {
                assert!(matches!(saved, Err(Failed::Unwanted)), "{saved:?}");
            } else {
                assert!(saved.is_ok(), "{saved:?}");
            }
        }
    }

    #[test]
    fn the_worker_saves_a_reply_only_while_its_still_wanted() {
        let (engine, account, id) = one_email();
        // Auto-Drafts turned off while AI was writing: dropped.
        assert!(matches!(
            save_draft(&engine, id, &options(), Asked::Worker),
            Err(Failed::Unwanted)
        ));
        let settings = AutomationSettings {
            draft_accounts: [(account, now_ms() - 60_000)].into(),
            ..Default::default()
        };
        engine.store().set_automation_settings(&settings).unwrap();
        // The user wrote a reply of their own meanwhile.
        let own = Draft {
            account,
            to: "dana@x.com".into(),
            subject: "Re: Lunch".into(),
            body: "Let me check.".into(),
            reply_to: Some(id),
            ..Default::default()
        };
        {
            let mut store = engine.store();
            let account = store.account(account).unwrap().unwrap();
            spark_mail::drafts::save(&mut store, &account, &own, &[], now_ms()).unwrap();
        }
        assert!(matches!(
            save_draft(&engine, id, &options(), Asked::Worker),
            Err(Failed::Unwanted)
        ));
        // Asked for by the user, it's written all the same.
        assert!(save_draft(&engine, id, &options(), Asked::User).is_ok());
    }
}
