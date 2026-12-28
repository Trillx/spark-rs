//! The user's own labels: any number on an email, beside the one Auto-Label
//! (`automation`) it may have. The user puts them on by hand, a rule does
//! (`rules`), or AI does, going by the label's description. Gmail keeps them
//! as labels and Outlook as categories, through `label_pushes`.

use serde::{Deserialize, Serialize};

/// Version 31. Safe to run again over itself.
pub(crate) const SCHEMA_LABELS: &str = "
CREATE TABLE IF NOT EXISTS labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    color TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    -- When AI began putting it on new mail (Unix ms); NULL: it doesn't.
    ai_since INTEGER,
    created_at INTEGER NOT NULL
);

-- `taken_off`: the user took it off, so nothing puts it back by itself.
CREATE TABLE IF NOT EXISTS message_labels (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    taken_off INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (message_id, label_id)
);
CREATE INDEX IF NOT EXISTS message_labels_label ON message_labels(label_id);
";

/// One of the user's labels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub id: i64,
    #[serde(flatten)]
    pub draft: LabelDraft,
}

/// What the user chooses about a label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelDraft {
    /// Its name here and on the servers.
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
    /// What mail it's for, in the user's words: AI goes by it.
    #[serde(default)]
    pub description: String,
    /// AI puts it on new mail that fits the description.
    #[serde(default)]
    pub ai: bool,
}
