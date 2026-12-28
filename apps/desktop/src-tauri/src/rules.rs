//! The user's rules: the commands behind Settings → Rules, and running
//! them. What they match and do is the store's (`spark_store`'s `rules`);
//! here they run on new mail as a sync brings it in, before it notifies
//! (`live::tell`), and when a label goes on (`labeled`). A worker beside
//! that catches up on what's left: mail from before the app was closed,
//! from senders just accepted, and mail a rule needs the text of, which it
//! downloads first.
//!
//! Rules go before AI (`automation`): it's woken once they ran, and looks
//! only at the Inbox, so mail they moved or finished gets no Auto-Label or
//! draft, as if the user had moved it. AI may have been given an email just
//! before a rule moved it. Its label still goes on then, and the rules that
//! wait for one run, but leave the email where it is; no draft is written
//! for it, as that's checked again when it's due.
//!
//! The store is held for a few emails at a time, and never with a lock of
//! this module's.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use spark_mail::Engine;
use spark_store::{Rule, RuleDraft, RulePreview, RuleRun, Sorted, now_ms};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use crate::mailbox::{Mailbox, text};
use crate::notify;

/// How often the worker looks without being woken, and how long it waits
/// to try again to download an email's text.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// Emails sorted with the store held once, and looked at for a preview.
const AT_ONCE: usize = 50;
const PREVIEWED_AT_ONCE: usize = 250;
/// After this many tries at an email's text, the rules go by its preview.
const MAX_FAILURES: u32 = 3;

const NO_ACCOUNTS: &str = "Rules need a real account. Add one in Settings → Accounts.";

#[derive(Default)]
pub struct Rules {
    wake: Notify,
    /// Mail whose text the rules need first, by id.
    waiting: Mutex<BTreeMap<i64, Waiting>>,
}

/// An email waiting for its text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Waiting {
    /// How often downloading it failed, and when it's tried again.
    failures: u32,
    retry_at: Option<Instant>,
    /// It just arrived in this account and hasn't notified: a rule may
    /// move it, which would make that wrong.
    arrived: Option<i64>,
}

impl Rules {
    /// These need their text before the rules can tell. The worker is woken
    /// for new ones only: it asks about those that wait itself, and would
    /// never rest.
    fn wait_for(&self, ids: &[i64]) {
        let mut waiting = self.waiting.lock().unwrap();
        let before = waiting.len();
        for &id in ids {
            waiting.entry(id).or_default();
        }
        if waiting.len() > before {
            self.wake.notify_one();
        }
    }

    /// Of mail that just arrived in `account`, what can notify now. The
    /// rest waits for its text, and notifies once that's been tried for.
    fn hold(&self, account: i64, arrived: &[i64]) -> Vec<i64> {
        let mut waiting = self.waiting.lock().unwrap();
        arrived
            .iter()
            .copied()
            .filter(|id| match waiting.get_mut(id) {
                Some(w) => {
                    w.arrived = Some(account);
                    false
                }
                None => true,
            })
            .collect()
    }

    /// Those to try for now.
    fn due(&self, now: Instant) -> Vec<i64> {
        let waiting = self.waiting.lock().unwrap();
        waiting
            .iter()
            .filter(|(_, w)| w.retry_at.is_none_or(|at| at <= now))
            .map(|(&id, _)| id)
            .collect()
    }

    /// Email `id` needn't wait any more. Returns the account it's to
    /// notify for, if it still is.
    fn settled(&self, id: i64) -> Option<i64> {
        self.waiting.lock().unwrap().remove(&id)?.arrived
    }

    /// Its text couldn't be downloaded: it's tried for again in a while.
    /// Being offline isn't held against it. Returns whether to give up, and
    /// the account it's to notify for: that doesn't wait any longer.
    fn failed(&self, id: i64, offline: bool, now: Instant) -> (bool, Option<i64>) {
        let mut waiting = self.waiting.lock().unwrap();
        let Some(w) = waiting.get_mut(&id) else {
            return (false, None);
        };
        if !offline {
            w.failures += 1;
        }
        w.retry_at = Some(now + LOOK_EVERY);
        (w.failures >= MAX_FAILURES, w.arrived.take())
    }
}

/// Starts the worker, whose first look catches up on mail left unsorted.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            round(&app).await;
            let rules = app.state::<Rules>();
            tokio::select! {
                () = rules.wake.notified() => {}
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
    });
}

/// There may be mail to sort (a sender was accepted): the worker looks now.
pub fn wake(app: &AppHandle) {
    app.state::<Rules>().wake.notify_one();
}

/// Runs the rules on what they haven't run on yet, in every account, and
/// queues changes for the servers. For the caller to tell the UI and the
/// user of; `needs_body` is seen to.
pub fn sort(app: &AppHandle, engine: &Engine) -> Sorted {
    let candidates = engine.store().rule_candidates();
    let ids = candidates.unwrap_or_else(|e| {
        eprintln!("spark-rs: rules: {e}");
        Vec::new()
    });
    run(app, engine, &ids)
}

/// A sync just brought `arrived` into `account`, and `sort` ran, saying to
/// `notify` about some mail: notifies about both, but not yet about mail
/// whose text a rule needs first.
pub fn announce(app: &AppHandle, engine: &Engine, account: i64, arrived: &[i64], notify: &[i64]) {
    let ready = app.state::<Rules>().hold(account, arrived);
    if !ready.is_empty() {
        notify::new_mail(app, engine, account, &ready, notify);
    }
    let others: Vec<i64> = notify
        .iter()
        .copied()
        .filter(|id| !ready.contains(id))
        .collect();
    notify_matched(app, engine, &others);
}

/// A label went on these emails, an Auto-Label or one of the user's: runs
/// the rules that waited for it, and tells the UI, the servers and the user
/// what came of it. Call it without holding the store.
pub fn labeled(app: &AppHandle, ids: &[i64]) {
    let mailbox = app.state::<Mailbox>();
    if ids.is_empty() || !mailbox.live() {
        return;
    }
    let engine = &mailbox.live.engine;
    let sorted = run(app, engine, ids);
    tell(app, engine, &sorted);
}

/// Runs the rules on these emails (`Store::run_rules`).
fn run(app: &AppHandle, engine: &Engine, ids: &[i64]) -> Sorted {
    let sorted = run_in_parts(ids, |part| engine.store().run_rules(part, now_ms(), false))
        .unwrap_or_else(|(sorted, e)| {
            eprintln!("spark-rs: rules: {e}");
            sorted
        });
    app.state::<Rules>().wait_for(&sorted.needs_body);
    nudge(app, &sorted);
    sorted
}

/// Does `work` on `ids` a few at a time, so that whatever else needs the
/// store gets its turn between them. If a part fails, what those before it
/// did comes back with why.
fn run_in_parts<E>(
    ids: &[i64],
    mut work: impl FnMut(&[i64]) -> Result<Sorted, E>,
) -> Result<Sorted, (Sorted, E)> {
    let mut all = Sorted::default();
    for part in ids.chunks(AT_ONCE) {
        match work(part) {
            Ok(sorted) => {
                all.changed.extend(sorted.changed);
                all.accounts.extend(sorted.accounts);
                all.runs.extend(sorted.runs);
                all.notify.extend(sorted.notify);
                all.needs_body.extend(sorted.needs_body);
            }
            Err(e) => return Err((all, e)),
        }
    }
    Ok(all)
}

/// The accounts whose mail changed send it to their servers.
fn nudge(app: &AppHandle, sorted: &Sorted) {
    // The first sync can be over before the mailbox is there to nudge.
    if let Some(mailbox) = app.try_state::<Mailbox>() {
        for &account in &sorted.accounts {
            mailbox.live.nudge(account);
        }
    }
}

/// Tells the UI what `run` changed, and the user of what it says to.
fn tell(app: &AppHandle, engine: &Engine, sorted: &Sorted) {
    if !sorted.changed.is_empty() {
        let _ = app.emit("mailbox-changed", ());
    }
    notify_matched(app, engine, &sorted.notify);
}

/// Notifies about mail rules say to, whichever accounts it's in.
fn notify_matched(app: &AppHandle, engine: &Engine, ids: &[i64]) {
    if ids.is_empty() {
        return;
    }
    let mut accounts: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    {
        let store = engine.store();
        for &id in ids {
            if let Ok(Some(m)) = store.message(id) {
                accounts.entry(m.account_id).or_default().push(id);
            }
        }
    }
    for (account, ids) in accounts {
        notify::new_mail(app, engine, account, &ids, &ids);
    }
}

/// One look of the worker's: sorts what's unsorted, then tries for the text
/// of the mail that waits for it.
async fn round(app: &AppHandle) {
    let mailbox = app.state::<Mailbox>();
    if !mailbox.live() {
        return;
    }
    let engine = mailbox.live.engine.clone();
    let rules = app.state::<Rules>();
    let sorted = sort(app, &engine);
    tell(app, &engine, &sorted);
    // Accounts found offline this round, whose other mail isn't tried.
    let mut offline: HashSet<i64> = HashSet::new();
    for id in rules.due(Instant::now()) {
        // It may have been read, or moved, or the rules changed meanwhile.
        let mut sorted = run(app, &engine, &[id]);
        let mut downloaded = false;
        let mut arrived = None;
        if !sorted.needs_body.is_empty() {
            let account = engine.store().message(id).ok().flatten();
            let account = account.map(|m| m.account_id).unwrap_or_default();
            let failure = if offline.contains(&account) {
                Some(true)
            } else {
                match engine.fetch_body(id).await {
                    Ok(filled) => {
                        downloaded = filled;
                        sorted = run(app, &engine, &[id]);
                        // Still without it: a try like any other that failed.
                        (!sorted.needs_body.is_empty()).then_some(false)
                    }
                    Err(e) => {
                        let network = matches!(e, spark_mail::Error::Network { .. });
                        if network {
                            offline.insert(account);
                        } else {
                            eprintln!("spark-rs: rules: email {id} couldn't be downloaded: {e}");
                        }
                        Some(network)
                    }
                }
            };
            if let Some(offline) = failure {
                let (give_up, to_notify) = rules.failed(id, offline, Instant::now());
                arrived = to_notify;
                if give_up {
                    let given_up = engine.store().run_rules(&[id], now_ms(), true);
                    match given_up {
                        Ok(by_preview) => {
                            nudge(app, &by_preview);
                            sorted = by_preview;
                        }
                        Err(e) => eprintln!("spark-rs: rules: {e}"),
                    }
                }
            }
        }
        if sorted.needs_body.is_empty() {
            arrived = rules.settled(id).or(arrived);
        }
        if downloaded {
            let _ = app.emit("mailbox-changed", ());
        }
        if let Some(account) = arrived {
            notify::new_mail(app, &engine, account, &[id], &sorted.notify);
        }
        tell(app, &engine, &sorted);
    }
}

fn live(mailbox: &Mailbox) -> Result<(), String> {
    if mailbox.live() {
        Ok(())
    } else {
        Err(NO_ACCOUNTS.into())
    }
}

/// Runs `work`, which holds the store again and again, off the threads that
/// keep the window and the syncs going.
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(text)?
}

/// The rules, in the order they run.
#[tauri::command]
pub fn list_rules(mailbox: State<'_, Mailbox>) -> Result<Vec<Rule>, String> {
    if !mailbox.live() {
        return Ok(Vec::new());
    }
    mailbox.live.engine.store().rules().map_err(text)
}

/// Adds a rule at the end (`id` null), or changes one.
#[tauri::command]
pub fn save_rule(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    id: Option<i64>,
    rule: RuleDraft,
) -> Result<Rule, String> {
    live(&mailbox)?;
    let saved = mailbox
        .live
        .engine
        .store()
        .save_rule(id, &rule, now_ms())
        .map_err(text)?;
    let _ = app.emit("rules-changed", ());
    Ok(saved)
}

#[tauri::command]
pub fn delete_rule(app: AppHandle, mailbox: State<'_, Mailbox>, id: i64) -> Result<(), String> {
    live(&mailbox)?;
    mailbox.live.engine.store().delete_rule(id).map_err(text)?;
    let _ = app.emit("rules-changed", ());
    Ok(())
}

#[tauri::command]
pub fn set_rule_enabled(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    id: i64,
    enabled: bool,
) -> Result<(), String> {
    live(&mailbox)?;
    mailbox
        .live
        .engine
        .store()
        .set_rule_enabled(id, enabled, now_ms())
        .map_err(text)?;
    let _ = app.emit("rules-changed", ());
    Ok(())
}

#[tauri::command]
pub fn reorder_rules(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    ids: Vec<i64>,
) -> Result<(), String> {
    live(&mailbox)?;
    mailbox
        .live
        .engine
        .store()
        .reorder_rules(&ids)
        .map_err(text)?;
    let _ = app.emit("rules-changed", ());
    Ok(())
}

/// What a rule that isn't saved would match in the Inbox now.
#[tauri::command]
pub async fn preview_rule(
    mailbox: State<'_, Mailbox>,
    rule: RuleDraft,
) -> Result<RulePreview, String> {
    live(&mailbox)?;
    let engine = mailbox.live.engine.clone();
    off_thread(move || {
        let ids = engine.store().rule_inbox().map_err(text)?;
        let mut preview = RulePreview::default();
        for part in ids.chunks(PREVIEWED_AT_ONCE) {
            let found = engine.store().preview_rule(&rule, part).map_err(text)?;
            preview.messages.extend(found.messages);
            preview.unknown += found.unknown;
        }
        Ok(preview)
    })
    .await
}

/// Runs a saved rule on mail that's here already. Returns the runs, for
/// `undo_rule_runs`.
#[tauri::command]
pub async fn apply_rule(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    id: i64,
    messages: Vec<i64>,
) -> Result<Vec<i64>, String> {
    live(&mailbox)?;
    let engine = mailbox.live.engine.clone();
    off_thread(move || {
        let applied = run_in_parts(&messages, |part| {
            engine.store().apply_rule(id, part, now_ms())
        });
        changed_by_hand(&app, applied).map(|sorted| sorted.runs)
    })
    .await
}

/// Puts mail back as it was before these runs.
#[tauri::command]
pub async fn undo_rule_runs(
    app: AppHandle,
    mailbox: State<'_, Mailbox>,
    runs: Vec<i64>,
) -> Result<(), String> {
    live(&mailbox)?;
    let engine = mailbox.live.engine.clone();
    off_thread(move || {
        // The last first, from part to part as within one.
        let mut runs = runs;
        runs.sort_unstable_by_key(|&run| std::cmp::Reverse(run));
        let undone = run_in_parts(&runs, |part| engine.store().undo_rule_runs(part, now_ms()));
        changed_by_hand(&app, undone).map(drop)
    })
    .await
}

/// Tells the UI and the servers what a rule the user applied, or undid,
/// changed: if it failed partway, what it did till then too.
fn changed_by_hand(
    app: &AppHandle,
    done: Result<Sorted, (Sorted, spark_store::Error)>,
) -> Result<Sorted, String> {
    let (sorted, failed) = match done {
        Ok(sorted) => (sorted, None),
        Err((sorted, e)) => (sorted, Some(text(e))),
    };
    if !sorted.changed.is_empty() {
        let _ = app.emit("mailbox-changed", ());
        nudge(app, &sorted);
    }
    failed.map_or(Ok(sorted), Err)
}

/// What the rules did, newest first: all of them, or `rule`.
#[tauri::command]
pub fn list_rule_runs(
    mailbox: State<'_, Mailbox>,
    rule: Option<i64>,
    limit: usize,
) -> Result<Vec<RuleRun>, String> {
    if !mailbox.live() {
        return Ok(Vec::new());
    }
    let store = mailbox.live.engine.store();
    store.rule_runs(rule, limit).map_err(text)
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[test]
    fn mail_that_waits_for_its_text_notifies_once_thats_tried_for() {
        let rules = Rules::default();
        let now = Instant::now();
        rules.wait_for(&[2, 3]);
        assert!(rules.wake.notified().now_or_never().is_some());
        rules.wait_for(&[2, 3]);
        assert!(rules.wake.notified().now_or_never().is_none());
        assert_eq!(rules.hold(7, &[1, 2]), [1]);
        assert_eq!(rules.due(now), [2, 3]);

        // Offline: it notifies, and is tried for again later, without end.
        for tried in 1..10 {
            let notifies = (tried == 1).then_some(7);
            assert_eq!(rules.failed(2, true, now), (false, notifies));
        }
        assert_eq!(rules.due(now), [3]);
        assert_eq!(rules.due(now + LOOK_EVERY), [2, 3]);

        // Refused by the server: a few times, then its preview will do.
        assert_eq!(rules.failed(2, false, now), (false, None));
        assert_eq!(rules.failed(2, false, now), (false, None));
        assert_eq!(rules.failed(2, false, now), (true, None));
        assert_eq!(rules.settled(2), None);

        rules.hold(7, &[3]);
        // Asked for again meanwhile: it's still to notify.
        rules.wait_for(&[3]);
        assert_eq!(rules.settled(3), Some(7));
        assert!(rules.due(now + LOOK_EVERY).is_empty());
        assert_eq!(rules.hold(7, &[2, 3]), [2, 3]);
    }

    #[test]
    fn work_goes_in_parts_and_keeps_what_was_done_before_one_failed() {
        let ids: Vec<i64> = (0..AT_ONCE as i64 * 2 + 1).collect();
        let done = |part: &[i64]| Sorted {
            changed: part.to_vec(),
            runs: vec![part[0]],
            ..Default::default()
        };
        let mut sizes = Vec::new();
        let all = run_in_parts(&ids, |part| {
            sizes.push(part.len());
            Ok::<_, ()>(done(part))
        })
        .unwrap();
        assert_eq!(sizes, [AT_ONCE, AT_ONCE, 1]);
        assert_eq!(all.changed, ids);
        assert_eq!(all.runs.len(), 3);

        let (before, why) = run_in_parts(&ids, |part| {
            if part[0] == 0 {
                Ok(done(part))
            } else {
                Err("no")
            }
        })
        .unwrap_err();
        assert_eq!((before.changed.len(), why), (AT_ONCE, "no"));
    }
}
