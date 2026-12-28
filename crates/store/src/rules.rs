//! The user's rules, which sort new mail as it arrives, in every account.
//! They run in order, and every rule that matches does its part: of two that
//! move an email, the first wins, and a rule may stop those below it. Each
//! rule run is logged with what it takes to undo it.

use serde::{Deserialize, Serialize};

/// Version 32. Safe to run again over itself.
pub(crate) const SCHEMA_RULES: &str = "
-- `rule` is a `RuleDraft` as JSON, but for `enabled`. `since`: mail from
-- before then isn't sorted unless the user asks (Unix ms); turning a rule
-- back on moves it.
CREATE TABLE IF NOT EXISTS rules (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    position INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    rule TEXT NOT NULL,
    since INTEGER NOT NULL,
    created_at INTEGER NOT NULL
);

-- Mail the rules have run on, once each. `stopped_by`: the rule that kept
-- those below it from running, which holds for those that wait for a label.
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
