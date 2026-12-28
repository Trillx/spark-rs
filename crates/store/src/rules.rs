//! The user's rules, which sort new mail as it arrives, in every account.
//! They run in order, and every rule that matches does its part: of two that
//! move an email, the first wins, and a rule may stop those below it. Each
//! rule run is logged with what it takes to undo it.
//!
//! New inbox mail goes through all of them once (`rules_checked`), when it
//! arrives or once its sender is accepted. A rule that asks for a label may
//! have to wait for it, as AI puts labels on later: `Store::run_rules` on
//! mail they've run on runs just those that hadn't their say.
//!
//! What a rule does goes through what the user's own changes do
//! (`Store::update_in`), so the server gets it the same way.

use std::collections::{BTreeSet, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    AutoLabel, Error, Message, MessageState, Patch, Result, Store, attachments_from_json,
    category_str, from_json, json, message_in, refused, set_muted_in,
};

/// Version 33. Safe to run again over itself.
pub(crate) const SCHEMA_RULES: &str = "
-- `rule` is a `RuleDraft` as JSON, but for `enabled`. `since`: mail from
-- before then isn't sorted unless the user asks (Unix ms); turning a rule
-- back on, or changing what it does, moves it. Beside the draft, the JSON
-- keeps what `Stored` has.
CREATE TABLE IF NOT EXISTS rules (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    position INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    rule TEXT NOT NULL,
    since INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

-- Mail the rules have run on, once each. `stopped_by`: the rule that kept
-- those below it from running, which holds for those that wait for a label;
-- 0 once the user undid what a rule did to it: none runs on it again.
CREATE TABLE IF NOT EXISTS rules_checked (
    message_id INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    checked_at INTEGER NOT NULL,
    stopped_by INTEGER
);

-- What each rule did: `did` in words, a JSON list, and `undo`, how the
-- email was before, as JSON.
CREATE TABLE IF NOT EXISTS rule_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    rule_id INTEGER REFERENCES rules(id) ON DELETE SET NULL,
    rule_name TEXT NOT NULL,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    did TEXT NOT NULL,
    undo TEXT NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS rule_runs_message ON rule_runs(message_id);
CREATE INDEX IF NOT EXISTS rule_runs_rule ON rule_runs(rule_id);

-- When each account was added (Unix ms; 0 for those from before this was
-- kept): its mail from before then was there already, so rules leave it be.
CREATE TABLE IF NOT EXISTS rule_accounts (
    account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    since INTEGER NOT NULL
);
INSERT OR IGNORE INTO rule_accounts (account_id, since) SELECT id, 0 FROM accounts;

-- The mail rules look for, asked for after every sync (`CANDIDATES`). A
-- message's state is kept after its text, so reading it from the row is slow:
-- the index has the columns it's limited by too, for SQLite to stay off it.
CREATE INDEX IF NOT EXISTS messages_to_sort ON messages(date, state, folder_only, screening)
    WHERE state = 'inbox' AND folder_only = 0 AND screening = 0;
";

/// What a condition looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleField {
    /// The sender's name or address.
    From,
    /// Anyone it's to or copied to, by name or address.
    To,
    Subject,
    /// The email's text.
    Body,
    /// Whether it has files; its condition has no values.
    Attachment,
    /// A file's name.
    FileName,
    /// A `Category`: `people`, `notifications` or `newsletters`.
    Category,
    /// `auto:toRespond` (an `AutoLabel`) or `label:12` (a `Label`'s id).
    Label,
}

/// `Attachment`, `Category` and `Label` take only `Is` and `IsNot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleOp {
    Contains,
    NotContains,
    Is,
    IsNot,
}

/// True if any of `values` matches; for `NotContains` and `IsNot`, if none
/// does. Capitals don't count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCondition {
    pub field: RuleField,
    pub op: RuleOp,
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleMatch {
    #[default]
    All,
    Any,
}

/// Only what can be undone: nothing here deletes or sends mail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RuleAction {
    /// For mail of the folder's own account only: a rule for several
    /// accounts has one of these per account.
    Move {
        folder: i64,
    },
    Done,
    /// One of the user's labels (`labels`).
    Label {
        label: i64,
    },
    Priority,
    Pin,
    Read,
    Mute,
}

/// A rule as the user writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDraft {
    pub name: String,
    pub enabled: bool,
    /// Only these accounts' mail; empty for every account's.
    #[serde(default)]
    pub accounts: Vec<i64>,
    #[serde(rename = "match", default)]
    pub matching: RuleMatch,
    pub conditions: Vec<RuleCondition>,
    pub actions: Vec<RuleAction>,
    /// Rules below it don't run on mail it matches.
    #[serde(default)]
    pub stop: bool,
    /// Notifies about mail it matches, even mail it moves out of the Inbox.
    #[serde(default)]
    pub notify: bool,
}

/// A saved rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: i64,
    pub created_at: i64,
    /// What stops part of it from working, e.g. its folder was deleted; the
    /// rest of it still works. What's gone has a negative id in `draft`,
    /// which nothing else has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    #[serde(flatten)]
    pub draft: RuleDraft,
}

/// The mail a rule would match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    pub messages: Vec<i64>,
    /// Emails it can't tell about, as their text isn't downloaded.
    pub unknown: usize,
}

/// What a rule did to one email, for the log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRun {
    pub id: i64,
    /// `None` once the rule is deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<i64>,
    pub rule_name: String,
    pub message_id: i64,
    pub from: String,
    pub subject: String,
    pub at: i64,
    /// In words: "Moved to PO Reports".
    pub did: Vec<String>,
    pub undone: bool,
}

/// What running rules, or undoing that, did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// The emails changed, and the accounts they're in, whose servers are to
    /// hear of it.
    pub changed: Vec<i64>,
    pub accounts: BTreeSet<i64>,
    /// The runs logged.
    pub runs: Vec<i64>,
    /// Unread mail a rule that says `notify` matched, changed or not.
    pub notify: Vec<i64>,
    /// Mail left as it was: what to do depends on its text, which isn't
    /// downloaded.
    pub needs_body: Vec<i64>,
}

/// How much older than a rule mail that came in after it was made may be
/// dated: the server's clock and this computer's differ.
const GRACE_MS: i64 = 5 * 60_000;

/// How long the log goes back, and how many runs it keeps. Those of the
/// last day stay whatever their number: a rule just run on a lot of mail can
/// still be undone.
const LOG_MS: i64 = 90 * 86_400_000;
const LOG_ROWS: i64 = 5_000;
const LOG_FRESH_MS: i64 = 86_400_000;

/// `rules_checked.stopped_by` for mail the user undid a run on.
const UNDONE: i64 = 0;

/// SQL: message `m` is mail rules sort: in the Inbox, past the Gatekeeper,
/// from someone else, and not a draft. Its first line is what the
/// `messages_to_sort` index holds.
const INBOX_MAIL: &str = "m.state = 'inbox' AND m.folder_only = 0 AND m.screening = 0
    AND NOT EXISTS (SELECT 1 FROM accounts a WHERE a.email = m.from_address COLLATE NOCASE)
    AND NOT EXISTS (SELECT 1 FROM draft_uploads d WHERE d.message_id = m.id)
    AND NOT EXISTS (SELECT 1 FROM folder_members fm JOIN folders f ON f.id = fm.folder_id
                    WHERE fm.message_id = m.id AND f.role = 'drafts')
    AND m.id NOT IN (SELECT draft_message FROM outbox WHERE draft_message IS NOT NULL)";

/// The mail from `?1` on that rules haven't run on, but for what else
/// `INBOX_MAIL` asks. Nearly all of it they have, which the two indexes
/// tell without reading a message.
const CANDIDATES: &str = "SELECT m.id FROM messages m INDEXED BY messages_to_sort
     WHERE m.state = 'inbox' AND m.folder_only = 0 AND m.screening = 0 AND m.date >= ?1
       AND NOT EXISTS (SELECT 1 FROM rules_checked c WHERE c.message_id = m.id)
     ORDER BY m.date DESC";

/// Every email a rule can be tried on, newest first.
fn inbox_sql() -> String {
    format!(
        "SELECT m.id FROM messages m INDEXED BY messages_to_sort
         WHERE {INBOX_MAIL} ORDER BY m.date DESC, m.id DESC"
    )
}

/// A rule as `rules.rule` keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    draft: RuleDraft,
    /// The newest message stored when it was made or turned on. Mail it's
    /// dated within `GRACE_MS` before is only sorted if it came in later.
    #[serde(default)]
    after: i64,
    #[serde(default)]
    known: Known,
}

/// What the accounts, folders and labels a rule names were when it was
/// saved. An account's or folder's id can be given to another once it's
/// gone, and mail mustn't be moved to that one instead; and one that comes
/// back (an account added again) gets another id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    #[serde(default)]
    accounts: Vec<KnownAccount>,
    #[serde(default)]
    folders: Vec<KnownFolder>,
    #[serde(default)]
    labels: Vec<KnownLabel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KnownAccount {
    id: i64,
    email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KnownFolder {
    id: i64,
    /// Its account's address.
    account: String,
    /// The server's name for it (`Folder::remote_id`).
    remote: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct KnownLabel {
    id: i64,
    name: String,
}

/// A rule ready to run or show: `draft` has the ids things have now, or a
/// negative one for what's gone.
#[derive(Clone, Debug)]
struct Loaded {
    id: i64,
    since: i64,
    after: i64,
    created_at: i64,
    problem: Option<String>,
    draft: RuleDraft,
}

impl Loaded {
    fn into_rule(self) -> Rule {
        Rule {
            id: self.id,
            created_at: self.created_at,
            problem: self.problem,
            draft: self.draft,
        }
    }

    /// Whether it's for account `account`'s mail.
    fn is_for(&self, account: i64) -> bool {
        self.draft.accounts.is_empty() || self.draft.accounts.contains(&account)
    }

    /// Whether `m` came in since it was made.
    fn sorts(&self, m: &Message) -> bool {
        self.is_for(m.account_id)
            && (m.date >= self.since || (m.date >= self.since - GRACE_MS && m.id > self.after))
    }
}

impl RuleDraft {
    fn looks_at(&self, field: RuleField) -> bool {
        self.conditions.iter().any(|c| c.field == field)
    }

    /// The labels its conditions ask for, as they name them.
    fn label_values(&self) -> impl Iterator<Item = &str> {
        self.conditions
            .iter()
            .filter(|c| c.field == RuleField::Label)
            .flat_map(|c| &c.values)
            .map(String::as_str)
    }
}

// ---- matching ----

/// Text as it's compared: capitals, line breaks and extra spaces don't count.
fn folded(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Someone an email is from or to, folded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Person {
    name: String,
    address: String,
    /// `Name <address>`, or just the address.
    shown: String,
}

impl Person {
    fn new(name: &str, address: &str) -> Self {
        let name = folded(name.trim().trim_matches('"'));
        let address = folded(address);
        let shown = if name.is_empty() {
            address.clone()
        } else {
            format!("{name} <{address}>")
        };
        Self {
            name,
            address,
            shown,
        }
    }

    /// From a display string, as recipients are stored.
    fn parse(shown: &str) -> Self {
        match shown
            .trim()
            .strip_suffix('>')
            .and_then(|s| s.rsplit_once('<'))
        {
            Some((name, address)) => Self::new(name, address),
            None => Self::new("", shown),
        }
    }

    fn matches(&self, value: &str, whole: bool) -> bool {
        if whole {
            value == self.address || value == self.name || value == self.shown
        } else {
            self.shown.contains(value)
        }
    }
}

/// An email's text, folded.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Text {
    Whole(String),
    /// Only its start: the rest isn't downloaded.
    Start(String),
}

/// What rules look at of an email.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Email {
    from: Person,
    /// To and Cc.
    to: Vec<Person>,
    subject: String,
    text: Text,
    /// Its files' names.
    files: Vec<String>,
    category: &'static str,
    /// As conditions name them: `auto:toRespond`, `label:12`.
    labels: HashSet<String>,
    /// The user's labels they took off it, which no rule puts back.
    taken_off: HashSet<i64>,
}

/// Whether condition `c` holds for `email`; `None` if that depends on text
/// that isn't downloaded.
fn holds(c: &RuleCondition, email: &Email) -> Option<bool> {
    let whole = matches!(c.op, RuleOp::Is | RuleOp::IsNot);
    let values: Vec<String> = c
        .values
        .iter()
        .map(|v| folded(v))
        .filter(|v| !v.is_empty())
        .collect();
    let any = |text: &str| {
        values.iter().any(|v| {
            if whole {
                text == v
            } else {
                text.contains(v.as_str())
            }
        })
    };
    let found = match c.field {
        RuleField::From => values.iter().any(|v| email.from.matches(v, whole)),
        RuleField::To => values
            .iter()
            .any(|v| email.to.iter().any(|p| p.matches(v, whole))),
        RuleField::Subject => any(&email.subject),
        RuleField::Body => match &email.text {
            Text::Whole(text) => any(text),
            // What its start has, the rest can't take away.
            Text::Start(start) if !whole && any(start) => true,
            Text::Start(_) => return None,
        },
        RuleField::Attachment => !email.files.is_empty(),
        RuleField::FileName => email.files.iter().any(|name| any(name)),
        RuleField::Category => any(email.category),
        // Ids, so as they are.
        RuleField::Label => c.values.iter().any(|v| email.labels.contains(v.trim())),
    };
    Some(found != matches!(c.op, RuleOp::NotContains | RuleOp::IsNot))
}

/// Whether `rule` matches `email`; `None` if that depends on text that
/// isn't downloaded. A rule without conditions matches nothing.
fn matches(rule: &RuleDraft, email: &Email) -> Option<bool> {
    if rule.conditions.is_empty() {
        return Some(false);
    }
    // One condition with this answer settles it.
    let settles = rule.matching == RuleMatch::Any;
    let mut unknown = false;
    for c in &rule.conditions {
        match holds(c, email) {
            Some(held) if held == settles => return Some(settles),
            Some(_) => {}
            None => unknown = true,
        }
    }
    (!unknown).then_some(!settles)
}

/// Which of `rules` (in order) run on an email: those that match it, down
/// to the first that stops the rest. A label one puts on counts for those
/// below it. `None` if any of that depends on text that isn't downloaded.
fn matching<'a>(rules: &[&'a Loaded], mut email: Email) -> Option<Vec<&'a Loaded>> {
    let mut run = Vec::new();
    for &rule in rules {
        if !matches(&rule.draft, &email)? {
            continue;
        }
        run.push(rule);
        for action in &rule.draft.actions {
            if let RuleAction::Label { label } = action
                && *label > 0
                && !email.taken_off.contains(label)
            {
                email.labels.insert(format!("label:{label}"));
            }
        }
        if rule.draft.stop {
            break;
        }
    }
    Some(run)
}

// ---- running ----

/// How to put back what a run changed: only what it did change is in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Undo {
    /// Where it put the email, out of the Inbox: its state, and its folder
    /// if that's Filed.
    #[serde(skip_serializing_if = "Option::is_none")]
    moved: Option<(MessageState, Option<i64>)>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    read: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    priority: bool,
    /// The conversation it muted.
    #[serde(skip_serializing_if = "Option::is_none")]
    muted: Option<i64>,
    /// The user's labels it put on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    labels: Vec<i64>,
}

/// The runs on an email that stand (not undone): the rules that ran, and
/// what they did.
fn standing_runs(conn: &Connection, id: i64) -> Result<Vec<(Option<i64>, Undo)>> {
    conn.prepare_cached("SELECT rule_id, undo FROM rule_runs WHERE message_id = ?1 AND undone = 0")?
        .query_map([id], |r| {
            Ok((
                r.get(0)?,
                serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
            ))
        })?
        .collect()
}

impl Store {
    /// The user's rules, in the order they run.
    pub fn rules(&self) -> Result<Vec<Rule>> {
        Ok(load(&self.conn, false)?
            .into_iter()
            .map(Loaded::into_rule)
            .collect())
    }

    /// Adds a rule at the end, or with `id` changes one. It sorts mail that
    /// comes in from `now` on, unless it's a change that makes no
    /// difference to what it does, like its name.
    pub fn save_rule(&mut self, id: Option<i64>, draft: &RuleDraft, now: i64) -> Result<Rule> {
        let tx = self.conn.transaction()?;
        let (draft, known) = checked(&tx, draft)?;
        let newest = newest_message(&tx)?;
        let before = match id {
            Some(id) => Some(
                load(&tx, false)?
                    .into_iter()
                    .find(|r| r.id == id)
                    .ok_or_else(|| refused("That rule is gone."))?,
            ),
            None => None,
        };
        let same = before.as_ref().filter(|b| {
            b.draft.enabled == draft.enabled
                && b.draft.accounts == draft.accounts
                && b.draft.matching == draft.matching
                && b.draft.conditions == draft.conditions
                && b.draft.actions == draft.actions
        });
        let (since, after) = same.map_or((now, newest), |b| (b.since, b.after));
        let enabled = draft.enabled;
        let rule = json(&Stored {
            draft,
            after,
            known,
        });
        let id = match before {
            Some(before) => {
                tx.execute(
                    "UPDATE rules SET enabled = ?2, rule = ?3, since = ?4 WHERE id = ?1",
                    params![before.id, enabled, rule, since],
                )?;
                before.id
            }
            None => {
                tx.execute(
                    "INSERT INTO rules (position, enabled, rule, since, created_at)
                     VALUES ((SELECT COALESCE(MAX(position) + 1, 0) FROM rules), ?1, ?2, ?3, ?4)",
                    params![enabled, rule, since, now],
                )?;
                tx.last_insert_rowid()
            }
        };
        let saved = load(&tx, false)?.into_iter().find(|r| r.id == id);
        tx.commit()?;
        Ok(saved.expect("just saved").into_rule())
    }

    /// Deletes a rule. What it did stays done, and in the log.
    pub fn delete_rule(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM rules WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Turns a rule on or off. Turned on, it sorts mail that comes in from
    /// `now` on.
    pub fn set_rule_enabled(&self, id: i64, enabled: bool, now: i64) -> Result<()> {
        let newest = newest_message(&self.conn)?;
        self.conn.execute(
            "UPDATE rules SET enabled = ?2,
                since = CASE WHEN ?2 THEN ?3 ELSE since END,
                rule = CASE WHEN ?2 THEN json_set(rule, '$.after', ?4) ELSE rule END
             WHERE id = ?1 AND enabled != ?2",
            params![id, enabled, now, newest],
        )?;
        Ok(())
    }

    /// Runs the rules in the order of `ids` from now on; any left out go
    /// after them, as they were.
    pub fn reorder_rules(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.conn.transaction()?;
        let mut order: Vec<i64> = Vec::new();
        let stored: Vec<i64> = tx
            .prepare("SELECT id FROM rules ORDER BY position, id")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_>>()?;
        for id in ids.iter().chain(&stored) {
            if stored.contains(id) && !order.contains(id) {
                order.push(*id);
            }
        }
        for (position, id) in order.iter().enumerate() {
            tx.execute(
                "UPDATE rules SET position = ?2 WHERE id = ?1",
                params![id, position as i64],
            )?;
        }
        tx.commit()
    }

    /// The mail the rules haven't run on yet, newest first: what came into
    /// the Inbox since the oldest of them was made (or turned on), past the
    /// Gatekeeper. Asked for after every sync, mostly with nothing new.
    pub fn rule_candidates(&self) -> Result<Vec<i64>> {
        let since: Option<i64> =
            self.conn
                .query_row("SELECT MIN(since) FROM rules WHERE enabled = 1", [], |r| {
                    r.get(0)
                })?;
        let Some(since) = since else {
            return Ok(Vec::new());
        };
        let unsorted: Vec<i64> = self
            .conn
            .prepare_cached(CANDIDATES)?
            .query_map([since - GRACE_MS], |r| r.get(0))?
            .collect::<Result<_>>()?;
        let mut candidates = Vec::new();
        for id in unsorted {
            if is_inbox_mail(&self.conn, id)? {
                candidates.push(id);
            }
        }
        Ok(candidates)
    }

    /// Runs the rules on these emails, each once: all of them on a
    /// candidate (`rule_candidates`); on one they've run on, those that ask
    /// for a label and hadn't matched, as one may have gone on since. Other
    /// mail is left alone. With `by_preview`, text that isn't downloaded is
    /// taken to be its preview; without, mail it matters for waits
    /// (`Sorted::needs_body`).
    ///
    /// All of it commits together, the log with what it says was done.
    pub fn run_rules(&mut self, ids: &[i64], now: i64, by_preview: bool) -> Result<Sorted> {
        let mut sorted = Sorted::default();
        let tx = self.conn.transaction()?;
        let rules = load(&tx, true)?;
        if rules.is_empty() {
            return Ok(sorted);
        }
        for &id in ids {
            run_on(&tx, &rules, id, now, by_preview, &mut sorted)?;
        }
        if !sorted.runs.is_empty() {
            trim_log(&tx, now)?;
        }
        tx.commit()?;
        Ok(sorted)
    }

    /// Every email `preview_rule` can look at: the Inbox's, newest first,
    /// but for mail waiting in the Gatekeeper.
    pub fn rule_inbox(&self) -> Result<Vec<i64>> {
        self.conn
            .prepare(&inbox_sql())?
            .query_map([], |r| r.get(0))?
            .collect()
    }

    /// Which of `ids` a rule that isn't saved matches, in their order. One
    /// still being written (a condition without its value) matches none.
    pub fn preview_rule(&self, draft: &RuleDraft, ids: &[i64]) -> Result<RulePreview> {
        let mut preview = RulePreview::default();
        if checked_conditions(&self.conn, &draft.conditions).is_err() {
            return Ok(preview);
        }
        for &id in ids {
            let Some(m) = message_in(&self.conn, id)? else {
                continue;
            };
            if !draft.accounts.is_empty() && !draft.accounts.contains(&m.account_id) {
                continue;
            }
            let email = email(&self.conn, &m, draft.looks_at(RuleField::Body), false)?;
            match matches(draft, &email) {
                Some(true) => preview.messages.push(id),
                Some(false) => {}
                None => preview.unknown += 1,
            }
        }
        Ok(preview)
    }

    /// Runs saved rule `rule` on the emails of `ids` it matches that are in
    /// the Inbox, whenever they came, and even if it's off: the user asked.
    /// The rules still run on them as they would have.
    pub fn apply_rule(&mut self, rule: i64, ids: &[i64], now: i64) -> Result<Sorted> {
        let mut sorted = Sorted::default();
        let tx = self.conn.transaction()?;
        let rule = load(&tx, false)?
            .into_iter()
            .find(|r| r.id == rule)
            .ok_or_else(|| refused("That rule is gone."))?;
        for &id in ids {
            if !is_inbox_mail(&tx, id)? {
                continue;
            }
            let Some(m) = message_in(&tx, id)?.filter(|m| rule.is_for(m.account_id)) else {
                continue;
            };
            let email = email(&tx, &m, rule.draft.looks_at(RuleField::Body), false)?;
            match matches(&rule.draft, &email) {
                Some(true) => {
                    let mut may_move = true;
                    perform(&tx, &rule, id, now, &mut may_move, &mut sorted)?;
                }
                Some(false) => {}
                None => sorted.needs_body.push(id),
            }
        }
        if !sorted.runs.is_empty() {
            trim_log(&tx, now)?;
        }
        tx.commit()?;
        Ok(sorted)
    }

    /// Puts mail back as it was before these runs, as far as it's still how
    /// they left it: what the user did since stays. The rules won't run on
    /// it again. A run undone already is left alone.
    pub fn undo_rule_runs(&mut self, runs: &[i64], now: i64) -> Result<Sorted> {
        let mut sorted = Sorted::default();
        let tx = self.conn.transaction()?;
        // The last first, as they were done on top of each other.
        let mut runs = runs.to_vec();
        runs.sort_unstable_by_key(|&run| std::cmp::Reverse(run));
        for run in &runs {
            let undone: Option<(i64, String)> = tx
                .prepare_cached(
                    "UPDATE rule_runs SET undone = 1 WHERE id = ?1 AND undone = 0
                     RETURNING message_id, undo",
                )?
                .query_row([run], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            let Some((id, undo)) = undone else {
                continue;
            };
            let undo: Undo = serde_json::from_str(&undo).unwrap_or_default();
            tx.prepare_cached(
                "INSERT INTO rules_checked (message_id, checked_at, stopped_by) VALUES (?1, ?2, ?3)
                 ON CONFLICT (message_id) DO UPDATE SET stopped_by = excluded.stopped_by",
            )?
            .execute(params![id, now, UNDONE])?;
            let Some(m) = message_in(&tx, id)? else {
                continue;
            };
            let patch = Patch {
                state: (undo.moved == Some((m.state, m.folder))).then_some(MessageState::Inbox),
                unread: (undo.read && !m.unread).then_some(true),
                pinned: (undo.pinned && m.pinned).then_some(false),
                priority: (undo.priority && m.priority).then_some(false),
                ..Default::default()
            };
            Store::update_in(&tx, id, &patch, now)?;
            if let Some(conversation) = undo.muted {
                // It may have been joined to another since.
                for c in BTreeSet::from([conversation, m.conversation]) {
                    set_muted_in(&tx, c, false)?;
                }
            }
            for label in undo.labels {
                remove_label(&tx, id, label)?;
            }
            sorted.runs.push(*run);
            sorted.accounts.insert(m.account_id);
            if !sorted.changed.contains(&id) {
                sorted.changed.push(id);
            }
        }
        tx.commit()?;
        Ok(sorted)
    }

    /// What the rules did, newest first: all of them, or `rule`.
    pub fn rule_runs(&self, rule: Option<i64>, limit: usize) -> Result<Vec<RuleRun>> {
        let sql = format!(
            "SELECT r.id, r.rule_id, r.rule_name, r.message_id,
                    CASE WHEN trim(m.from_name) = '' THEN m.from_address ELSE m.from_name END,
                    m.subject, r.at, r.did, r.undone
             FROM rule_runs r CROSS JOIN messages m ON m.id = r.message_id
             WHERE {} ORDER BY r.id DESC LIMIT ?2",
            if rule.is_some() {
                "r.rule_id = ?1"
            } else {
                "?1 IS NULL"
            }
        );
        let mut stmt = self.conn.prepare(&sql)?;
        stmt.query_map(params![rule, limit.min(i64::MAX as usize) as i64], |r| {
            Ok(RuleRun {
                id: r.get(0)?,
                rule_id: r.get(1)?,
                rule_name: r.get(2)?,
                message_id: r.get(3)?,
                from: r.get(4)?,
                subject: r.get(5)?,
                at: r.get(6)?,
                did: from_json(&r.get::<_, String>(7)?),
                undone: r.get(8)?,
            })
        })?
        .collect()
    }
}

/// Runs `rules` (those that are on, in order) on email `id`: see
/// `Store::run_rules`.
fn run_on(
    conn: &Connection,
    rules: &[Loaded],
    id: i64,
    now: i64,
    by_preview: bool,
    sorted: &mut Sorted,
) -> Result<()> {
    let ran: Option<Option<i64>> = conn
        .prepare_cached("SELECT stopped_by FROM rules_checked WHERE message_id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()?;
    if ran == Some(Some(UNDONE)) || (ran.is_none() && !is_inbox_mail(conn, id)?) {
        return Ok(());
    }
    let Some(m) = message_in(conn, id)? else {
        return Ok(());
    };
    let added: i64 = conn
        .prepare_cached("SELECT since FROM rule_accounts WHERE account_id = ?1")?
        .query_row([m.account_id], |r| r.get(0))
        .optional()?
        .unwrap_or(0);
    let mut run: Vec<&Loaded> = rules
        .iter()
        .filter(|r| m.date >= added && r.sorts(&m))
        .collect();
    let mut may_move = m.state == MessageState::Inbox;
    if let Some(stopped_by) = ran {
        let before = standing_runs(conn, id)?;
        // Mail the user has dealt with since is theirs. Where a rule put
        // it, the others still have their say, but not on where it goes.
        let left_there = before
            .iter()
            .any(|(_, undo)| undo.moved == Some((m.state, m.folder)));
        if m.state != MessageState::Inbox && !left_there {
            return Ok(());
        }
        may_move &= before.iter().all(|(_, undo)| undo.moved.is_none());
        if let Some(at) = stopped_by.and_then(|s| rules.iter().position(|r| r.id == s)) {
            let above: HashSet<i64> = rules[..at].iter().map(|r| r.id).collect();
            run.retain(|r| above.contains(&r.id));
        }
        run.retain(|r| {
            r.draft.looks_at(RuleField::Label) && before.iter().all(|(rule, _)| *rule != Some(r.id))
        });
    }
    let run = if run.is_empty() {
        run
    } else {
        let text = run.iter().any(|r| r.draft.looks_at(RuleField::Body));
        let Some(matching) = matching(&run, email(conn, &m, text, by_preview)?) else {
            sorted.needs_body.push(id);
            return Ok(());
        };
        matching
    };
    for rule in &run {
        perform(conn, rule, id, now, &mut may_move, sorted)?;
    }
    if m.unread && run.iter().any(|r| r.draft.notify) {
        sorted.notify.push(id);
    }
    let stopped_by = run.last().filter(|r| r.draft.stop).map(|r| r.id);
    conn.prepare_cached(
        "INSERT INTO rules_checked (message_id, checked_at, stopped_by) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id) DO UPDATE SET
            stopped_by = COALESCE(excluded.stopped_by, stopped_by)",
    )?
    .execute(params![id, now, stopped_by])?;
    Ok(())
}

/// Does what `rule` does to email `id`, and logs it if that changed
/// anything. It's moved (or Done) only while `may_move`: the first rule to
/// do so wins.
fn perform(
    conn: &Connection,
    rule: &Loaded,
    id: i64,
    now: i64,
    may_move: &mut bool,
    sorted: &mut Sorted,
) -> Result<()> {
    let Some(m) = message_in(conn, id)? else {
        return Ok(());
    };
    let mut patch = Patch::default();
    let mut undo = Undo::default();
    let mut did: Vec<String> = Vec::new();
    for action in &rule.draft.actions {
        match action {
            RuleAction::Move { folder } => {
                if *may_move && let Some(name) = folder_name(conn, *folder, m.account_id)? {
                    *may_move = false;
                    patch.folder = Some(*folder);
                    did.push(format!("Moved to {name}"));
                }
            }
            RuleAction::Done => {
                if *may_move {
                    *may_move = false;
                    patch.state = Some(MessageState::Done);
                    did.push("Marked as Done".into());
                }
            }
            RuleAction::Label { label } => {
                if let Some(name) = label_name(conn, *label)?
                    && add_label(conn, id, *label)?
                {
                    undo.labels.push(*label);
                    did.push(format!("Labeled {name}"));
                }
            }
            RuleAction::Priority => {
                if !m.priority && !undo.priority {
                    undo.priority = true;
                    patch.priority = Some(true);
                    did.push("Marked as Priority".into());
                }
            }
            RuleAction::Pin => {
                if !m.pinned && !undo.pinned {
                    undo.pinned = true;
                    patch.pinned = Some(true);
                    did.push("Pinned".into());
                }
            }
            RuleAction::Read => {
                if m.unread && !undo.read {
                    undo.read = true;
                    patch.unread = Some(false);
                    did.push("Marked as read".into());
                }
            }
            RuleAction::Mute => {
                if set_muted_in(conn, m.conversation, true)? {
                    undo.muted = Some(m.conversation);
                    did.push("Muted".into());
                }
            }
        }
    }
    if did.is_empty() {
        return Ok(());
    }
    let after = Store::update_in(conn, id, &patch, now)?;
    if patch.folder.is_some() || patch.state.is_some() {
        undo.moved = after.map(|m| (m.state, m.folder));
    }
    conn.prepare_cached(
        "INSERT INTO rule_runs (rule_id, rule_name, message_id, at, did, undo)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        rule.id,
        rule.draft.name,
        id,
        now,
        json(&did),
        json(&undo)
    ])?;
    sorted.runs.push(conn.last_insert_rowid());
    sorted.accounts.insert(m.account_id);
    if !sorted.changed.contains(&id) {
        sorted.changed.push(id);
    }
    Ok(())
}

/// Puts one of the user's labels on an email, and queues that for the
/// server, unless it's on or the user took it off. Returns whether it went
/// on. What puts labels on by hand is `labels`' to do; rules only need this.
fn add_label(conn: &Connection, id: i64, label: i64) -> Result<bool> {
    let added = conn
        .prepare_cached(
            "INSERT OR IGNORE INTO message_labels (message_id, label_id) VALUES (?1, ?2)",
        )?
        .execute(params![id, label])?
        > 0;
    if added {
        push_label(conn, id, label, true)?;
    }
    Ok(added)
}

/// Undoes `add_label`, unless the user took it off since. A rule (or AI)
/// may put it on again: the user undid the rule, they didn't take it off.
fn remove_label(conn: &Connection, id: i64, label: i64) -> Result<()> {
    let removed = conn.execute(
        "DELETE FROM message_labels WHERE message_id = ?1 AND label_id = ?2 AND taken_off = 0",
        params![id, label],
    )? > 0;
    if removed {
        push_label(conn, id, label, false)?;
    }
    Ok(())
}

/// Queues putting a label on an email's server copy, or taking it off, in
/// the accounts that keep labels there.
fn push_label(conn: &Connection, id: i64, label: i64, adding: bool) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO label_pushes (message_id, name, adding)
         SELECT m.id, l.name, ?3 FROM messages m
         JOIN accounts a ON a.id = m.account_id JOIN labels l ON l.id = ?2
         WHERE m.id = ?1 AND a.kind != 'imap'
         ON CONFLICT (message_id, name) DO UPDATE SET adding = excluded.adding",
    )?
    .execute(params![id, label, adding])?;
    Ok(())
}

/// Whether email `id` is mail rules sort (`INBOX_MAIL`).
fn is_inbox_mail(conn: &Connection, id: i64) -> Result<bool> {
    conn.prepare_cached(&format!(
        "SELECT EXISTS (SELECT 1 FROM messages m WHERE m.id = ?1 AND {INBOX_MAIL})"
    ))?
    .query_row([id], |r| r.get(0))
}

/// What rules look at of email `m`; its text is read only if one looks at
/// it (`with_text`).
fn email(conn: &Connection, m: &Message, with_text: bool, by_preview: bool) -> Result<Email> {
    let (cc, files, text, missing): (String, String, Option<String>, bool) = conn
        .prepare_cached(
            "SELECT cc_list, attachments, CASE WHEN ?2 THEN text_body END, body_missing
             FROM messages WHERE id = ?1",
        )?
        .query_row(params![m.id, with_text], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
    let text = folded(&text.unwrap_or_default());
    let mut labels: HashSet<String> = m.labels.iter().map(|l| format!("label:{l}")).collect();
    labels.extend(m.auto_label.map(|l| format!("auto:{}", l.as_str())));
    let taken_off = conn
        .prepare_cached(
            "SELECT label_id FROM message_labels WHERE message_id = ?1 AND taken_off = 1",
        )?
        .query_map([m.id], |r| r.get(0))?
        .collect::<Result<_>>()?;
    Ok(Email {
        from: Person::new(&m.from_name, &m.from_address),
        to: m
            .to
            .iter()
            .chain(&from_json(&cc))
            .map(|p| Person::parse(p))
            .collect(),
        subject: folded(&m.subject),
        text: if missing && !by_preview {
            Text::Start(text)
        } else {
            Text::Whole(text)
        },
        files: attachments_from_json(&files)
            .iter()
            .map(|a| folded(&a.name))
            .collect(),
        category: category_str(m.category),
        labels,
        taken_off,
    })
}

fn trim_log(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM rule_runs WHERE at < ?1 OR (at < ?2 AND id <= COALESCE(
             (SELECT id FROM rule_runs ORDER BY id DESC LIMIT 1 OFFSET ?3), 0))",
        params![now - LOG_MS, now - LOG_FRESH_MS, LOG_ROWS],
    )?;
    Ok(())
}

fn newest_message(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| {
        r.get(0)
    })
}

/// Folder `id`'s name, if mail of `account` can be moved there.
fn folder_name(conn: &Connection, id: i64, account: i64) -> Result<Option<String>> {
    conn.prepare_cached(
        "SELECT name FROM folders WHERE id = ?1 AND account_id = ?2 AND selectable = 1",
    )?
    .query_row([id, account], |r| r.get(0))
    .optional()
}

fn label_name(conn: &Connection, id: i64) -> Result<Option<String>> {
    conn.prepare_cached("SELECT name FROM labels WHERE id = ?1")?
        .query_row([id], |r| r.get(0))
        .optional()
}

// ---- what's stored ----

/// The rules in order, or only those that are on, with what they name as it
/// is now. One that can't be read (a newer version's) is left out.
fn load(conn: &Connection, only_on: bool) -> Result<Vec<Loaded>> {
    let rows: Vec<(i64, bool, String, i64, i64)> = conn
        .prepare_cached(
            "SELECT id, enabled, rule, since, created_at FROM rules
             WHERE enabled = 1 OR NOT ?1 ORDER BY position, id",
        )?
        .query_map([only_on], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_>>()?;
    let mut rules = Vec::with_capacity(rows.len());
    for (id, enabled, rule, since, created_at) in rows {
        let Ok(stored) = serde_json::from_str::<Stored>(&rule) else {
            continue;
        };
        let after = stored.after;
        let (mut draft, problem) = as_now(conn, stored)?;
        draft.enabled = enabled;
        rules.push(Loaded {
            id,
            since,
            after,
            created_at,
            problem,
            draft,
        });
    }
    Ok(rules)
}

/// A stored rule with the ids its accounts, folders and labels have now,
/// and what to tell the user of those that are gone.
fn as_now(conn: &Connection, stored: Stored) -> Result<(RuleDraft, Option<String>)> {
    let Stored {
        mut draft, known, ..
    } = stored;
    let mut problems: Vec<String> = Vec::new();
    let mut gone = |what: String| {
        if !problems.contains(&what) {
            problems.push(what);
        }
    };
    for account in &mut draft.accounts {
        let was = known.accounts.iter().find(|k| k.id == *account);
        let now: Option<i64> = conn
            .prepare_cached(
                "SELECT id FROM accounts WHERE CASE WHEN ?2 IS NULL THEN id = ?1 ELSE email = ?2 END",
            )?
            .query_row(params![*account, was.map(|k| &k.email)], |r| r.get(0))
            .optional()?;
        if now.is_none() {
            gone(match was {
                Some(k) => format!("The account {} was removed.", k.email),
                None => "One of its accounts was removed.".into(),
            });
        }
        *account = now.unwrap_or(-account.abs());
    }
    for action in &mut draft.actions {
        match action {
            RuleAction::Move { folder } => {
                let was = known.folders.iter().find(|k| k.id == *folder);
                let now: Option<i64> = conn
                    .prepare_cached(
                        "SELECT f.id FROM folders f JOIN accounts a ON a.id = f.account_id
                         WHERE f.selectable = 1 AND CASE WHEN ?2 IS NULL THEN f.id = ?1
                               ELSE a.email = ?2 AND f.remote_id = ?3 END",
                    )?
                    .query_row(
                        params![*folder, was.map(|k| &k.account), was.map(|k| &k.remote)],
                        |r| r.get(0),
                    )
                    .optional()?;
                if now.is_none() {
                    gone(match was {
                        Some(k) => {
                            format!("The folder {} is gone, so no mail is moved there.", k.name)
                        }
                        None => "Its folder is gone, so no mail is moved there.".into(),
                    });
                }
                *folder = now.unwrap_or(-folder.abs());
            }
            RuleAction::Label { label } if label_name(conn, *label)?.is_none() => {
                gone(label_gone(&known, *label));
                *label = -label.abs();
            }
            _ => {}
        }
    }
    for id in draft.label_values().filter_map(own_label) {
        if label_name(conn, id)?.is_none() {
            gone(label_gone(&known, id));
        }
    }
    Ok((draft, (!problems.is_empty()).then(|| problems.join(" "))))
}

fn label_gone(known: &Known, id: i64) -> String {
    match known.labels.iter().find(|k| k.id == id) {
        Some(k) => format!("The label {} was deleted.", k.name),
        None => "Its label was deleted.".into(),
    }
}

/// The id in a condition's `label:12`; `None` for an Auto-Label.
fn own_label(value: &str) -> Option<i64> {
    value.trim().strip_prefix("label:")?.parse().ok()
}

/// A rule the user wrote, tidied up to be saved, and what it names. An
/// error worded for them if it can't work.
fn checked(conn: &Connection, draft: &RuleDraft) -> Result<(RuleDraft, Known)> {
    let mut known = Known::default();
    let name = draft.name.trim();
    if name.is_empty() {
        return Err(refused("Give the rule a name."));
    }
    let conditions = checked_conditions(conn, &draft.conditions)?;
    // Notifying is something to do, and so is keeping mail from the rules below.
    if draft.actions.is_empty() && !draft.notify && !draft.stop {
        return Err(refused("Choose at least one thing for the rule to do."));
    }
    let mut accounts = Vec::new();
    for &id in &draft.accounts {
        let email: Option<String> = conn
            .query_row("SELECT email FROM accounts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        // One removed since can't be shown to be taken off, so it just goes.
        if let Some(email) = email
            && !accounts.contains(&id)
        {
            accounts.push(id);
            known.accounts.push(KnownAccount { id, email });
        }
    }
    // Without any left it would be for every account.
    if accounts.is_empty() && !draft.accounts.is_empty() {
        return Err(refused(
            "The account this rule was for is gone. Choose which accounts it's for.",
        ));
    }
    for action in &draft.actions {
        match action {
            RuleAction::Move { folder } => known.folders.push(movable(conn, *folder)?),
            RuleAction::Label { label } => match label_name(conn, *label)? {
                Some(name) => known.labels.push(KnownLabel { id: *label, name }),
                None => return Err(refused("That label is gone. Choose another.")),
            },
            _ => {}
        }
    }
    let draft = RuleDraft {
        name: name.to_owned(),
        accounts,
        conditions,
        ..draft.clone()
    };
    for id in draft.label_values().filter_map(own_label) {
        if let Some(name) = label_name(conn, id)? {
            known.labels.push(KnownLabel { id, name });
        }
    }
    Ok((draft, known))
}

/// The folder a rule moves mail to: one of the user's own that holds mail.
fn movable(conn: &Connection, id: i64) -> Result<KnownFolder> {
    let found: Option<(KnownFolder, Option<String>, bool)> = conn
        .query_row(
            "SELECT a.email, f.remote_id, f.name, f.role, f.selectable
             FROM folders f JOIN accounts a ON a.id = f.account_id WHERE f.id = ?1",
            [id],
            |r| {
                let folder = KnownFolder {
                    id,
                    account: r.get(0)?,
                    remote: r.get(1)?,
                    name: r.get(2)?,
                };
                Ok((folder, r.get(3)?, r.get(4)?))
            },
        )
        .optional()?;
    match found {
        None => Err(refused("That folder is gone. Choose another.")),
        Some((_, Some(_), _)) => Err(refused(
            "A rule can only move mail to a folder of your own.",
        )),
        Some((_, _, false)) => Err(refused("That folder only holds other folders.")),
        Some((folder, None, true)) => Ok(folder),
    }
}

/// Conditions without the space around their values, or an error worded for
/// the user.
fn checked_conditions(
    conn: &Connection,
    conditions: &[RuleCondition],
) -> Result<Vec<RuleCondition>> {
    if conditions.is_empty() {
        return Err(refused("Add at least one condition."));
    }
    conditions
        .iter()
        .map(|c| {
            let whole = matches!(c.op, RuleOp::Is | RuleOp::IsNot);
            let field = match c.field {
                RuleField::Attachment => "Attachments",
                RuleField::Category => "A category",
                RuleField::Label => "A label",
                _ => "",
            };
            if !field.is_empty() && !whole {
                return Err(refused(&format!(
                    "{field} can't be searched for text. Choose “is” or “is not”."
                )));
            }
            if c.field == RuleField::Attachment {
                return Ok(RuleCondition {
                    values: Vec::new(),
                    ..c.clone()
                });
            }
            let values: Vec<String> = c
                .values
                .iter()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .collect();
            if values.is_empty() {
                return Err(refused("Fill in every condition, or remove the empty one."));
            }
            for value in &values {
                match c.field {
                    RuleField::Category
                        if !["people", "notifications", "newsletters"]
                            .contains(&value.as_str()) =>
                    {
                        return Err(refused("There's no such category."));
                    }
                    RuleField::Label => check_label(conn, value)?,
                    _ => {}
                }
            }
            Ok(RuleCondition {
                values,
                ..c.clone()
            })
        })
        .collect()
}

/// That a condition's label is there.
fn check_label(conn: &Connection, value: &str) -> std::result::Result<(), Error> {
    let there = match value.strip_prefix("auto:") {
        Some(auto) => AutoLabel::parse(auto).is_some(),
        None => match own_label(value) {
            Some(id) => label_name(conn, id)?.is_some(),
            None => false,
        },
    };
    if there {
        Ok(())
    } else {
        Err(refused("That label is gone. Choose another."))
    }
}

/// Account `id` was just added: rules sort what it gets from now on, not
/// the mail it comes with.
pub(crate) fn account_added(conn: &Connection, id: i64, now: i64) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO rule_accounts (account_id, since) VALUES (?1, ?2)",
        params![id, now],
    )?;
    Ok(())
}

/// Folders of account `account` were renamed on the server, from one
/// `remote_id` to another: rules that move mail there still do.
pub(crate) fn folders_renamed(
    conn: &Connection,
    account: i64,
    renames: &[(String, String)],
) -> Result<()> {
    let email: String =
        conn.query_row("SELECT email FROM accounts WHERE id = ?1", [account], |r| {
            r.get(0)
        })?;
    let rules: Vec<(i64, String)> = conn
        .prepare("SELECT id, rule FROM rules")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    for (id, rule) in rules {
        let Ok(mut stored) = serde_json::from_str::<Stored>(&rule) else {
            continue;
        };
        let mut changed = false;
        for folder in &mut stored.known.folders {
            if folder.account.eq_ignore_ascii_case(&email)
                && let Some((_, to)) = renames.iter().find(|(from, _)| *from == folder.remote)
            {
                folder.remote = to.clone();
                changed = true;
            }
        }
        if changed {
            conn.execute(
                "UPDATE rules SET rule = ?2 WHERE id = ?1",
                params![id, json(&stored)],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
