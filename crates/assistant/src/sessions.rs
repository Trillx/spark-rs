//! Saved chats: one JSON file each, holding what the model saw (the turns,
//! with tool results and thinking blocks, so a chat can go on where it left
//! off) and what the chat shows (the entries). The pictures and PDFs the
//! model was shown are files of their own beside it, since the chat's is
//! written again with every step, and so are copies of the ones the user
//! attached.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use spark_ai::{FilePart, Part, Role, Tool, Turn};

use super::attached::ChatFile;
use super::tools::{Card, CardState, EmailRef, FileRef};

/// Older chats beyond this many are deleted.
const KEEP: usize = 50;
/// Titles are the first question, cut here.
const TITLE_CHARS: usize = 80;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created: i64,
    pub updated: i64,
    /// Fixed for the chat: a changed system prompt would void the model's
    /// earlier thinking.
    pub system: String,
    /// Which tools its turns were written with (`tools_mark`).
    #[serde(default)]
    pub tools: u64,
    /// How many files it was given, for the next one's key.
    #[serde(default)]
    pub files: u32,
    /// The files the user attached, over the whole chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached: Vec<ChatFile>,
    pub turns: Vec<Turn>,
    pub entries: Vec<Entry>,
}

/// Tells one set of tools from another.
pub fn tools_mark(tools: &[Tool]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for tool in tools {
        (&tool.name, &tool.description, tool.input_schema.to_string()).hash(&mut hasher);
    }
    hasher.finish()
}

/// What the model is told in place of a file that's gone.
const FILE_GONE: &str =
    "[This file isn't in the chat anymore. Call read_attachment again to see it.]";

/// A line of the chat as the panel shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "camelCase")]
pub enum Entry {
    User {
        /// Empty when they sent only files.
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatFile>,
    },
    Assistant {
        answer: Answer,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Text and cards, in the order they came.
    pub blocks: Vec<Block>,
    /// What it did along the way, e.g. "Checking your emails".
    pub steps: Vec<String>,
    /// The emails the tools returned, for the citations in the text.
    pub emails: Vec<EmailRef>,
    /// The attachments and pictures it read, to open from the chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
    pub status: Status,
    /// Why it failed or was refused, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
// An answer has a handful of these.
#[allow(clippy::large_enum_variant)]
pub enum Block {
    Text { text: String },
    Card { card: Card },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Working,
    Done,
    /// Stopped at the length limit.
    Truncated,
    /// The user stopped it.
    Stopped,
    /// The provider declined.
    Refused,
    Failed,
}

/// Where an answer's text stood, to go back to after a refusal.
pub struct Mark {
    blocks: usize,
    text: usize,
}

/// What's between two paragraphs of Markdown.
pub const PARAGRAPH: &str = "\n\n";

impl Answer {
    pub fn push_text(&mut self, text: &str) {
        match self.blocks.last_mut() {
            Some(Block::Text { text: last }) => last.push_str(text),
            _ => self.blocks.push(Block::Text {
                text: text.to_owned(),
            }),
        }
    }

    /// Has more text start a paragraph, if it would go on in one. Returns
    /// whether that took a [`PARAGRAPH`].
    pub fn end_paragraph(&mut self) -> bool {
        match self.blocks.last_mut() {
            Some(Block::Text { text }) if !text.trim().is_empty() && !text.ends_with(PARAGRAPH) => {
                text.push_str(PARAGRAPH);
                true
            }
            _ => false,
        }
    }

    pub fn push_card(&mut self, card: Card) {
        self.blocks.push(Block::Card { card });
    }

    /// Replaces the card with the same id.
    pub fn update_card(&mut self, card: &Card) {
        for block in &mut self.blocks {
            if let Block::Card { card: old } = block
                && old.id() == card.id()
            {
                *old = card.clone();
            }
        }
    }

    pub fn add_emails(&mut self, emails: &[EmailRef]) {
        for email in emails {
            match self.emails.iter_mut().find(|e| e.id == email.id) {
                Some(known) => *known = email.clone(),
                None => self.emails.push(email.clone()),
            }
        }
    }

    pub fn add_file(&mut self, file: &FileRef) {
        if !self.files.contains(file) {
            self.files.push(file.clone());
        }
    }

    pub fn mark(&self) -> Mark {
        Mark {
            blocks: self.blocks.len(),
            text: match self.blocks.last() {
                Some(Block::Text { text }) => text.len(),
                _ => 0,
            },
        }
    }

    /// Drops the text that came after `mark`.
    pub fn rewind(&mut self, mark: &Mark) {
        self.blocks.truncate(mark.blocks);
        if let Some(Block::Text { text }) = self.blocks.last_mut() {
            text.truncate(mark.text);
        }
        if matches!(self.blocks.last(), Some(Block::Text { text }) if text.is_empty()) {
            self.blocks.pop();
        }
    }

    /// The text of the answer, for tests and titles.
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Text { text } => Some(text.as_str()),
                Block::Card { .. } => None,
            })
            .collect()
    }
}

/// A chat in the history list.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub id: String,
    pub title: String,
    pub updated: i64,
}

impl Session {
    pub fn new(id: String, system: String, question: &str, now: i64) -> Self {
        let mut session = Self {
            id,
            title: String::new(),
            created: now,
            updated: now,
            system,
            tools: 0,
            files: 0,
            attached: Vec::new(),
            turns: Vec::new(),
            entries: Vec::new(),
        };
        session.set_title(question);
        session
    }

    /// Names the chat after `text`, on one line and cut to length.
    pub fn set_title(&mut self, text: &str) {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.title = match line.char_indices().nth(TITLE_CHARS) {
            Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
            None => line,
        };
    }

    /// Gets a saved chat ready to go on with `tools`. The model's earlier
    /// thinking counts only with the tools it had then: with others, the
    /// provider can refuse the whole chat, but not one without the thinking.
    pub fn resume(&mut self, tools: u64) {
        self.seal();
        if self.tools != tools {
            self.tools = tools;
            forget_thinking(&mut self.turns);
        }
    }

    /// The size of the files its turns carry, as sent.
    pub fn files_size(&self) -> usize {
        self.turns
            .iter()
            .flat_map(Turn::files)
            .map(|f| f.data.len())
            .sum()
    }

    /// The answer being written: the last entry.
    pub fn answer(&mut self) -> &mut Answer {
        if !matches!(self.entries.last(), Some(Entry::Assistant { .. })) {
            self.entries.push(Entry::Assistant {
                answer: Answer::default(),
            });
        }
        match self.entries.last_mut() {
            Some(Entry::Assistant { answer }) => answer,
            _ => unreachable!(),
        }
    }

    /// Ends an answer that was cut short (stopped, or the app quit): tool
    /// calls left without results get results saying so, since the model
    /// can't go on without them, and cards still waiting count as skipped.
    /// Results already in hand stay as they are.
    pub fn seal(&mut self) {
        if let Some(i) = self.turns.iter().rposition(|t| t.role == Role::Assistant) {
            let answered: Vec<&str> = match self.turns.get(i + 1) {
                Some(next) => next
                    .parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::ToolResult { id, .. } => Some(id.as_str()),
                        _ => None,
                    })
                    .collect(),
                None => Vec::new(),
            };
            let missing: Vec<Part> = self.turns[i]
                .tool_calls()
                .filter(|(id, _, _)| !answered.contains(id))
                .map(|(id, _, _)| Part::ToolResult {
                    id: id.to_owned(),
                    content: "The user stopped the assistant before this ran.".into(),
                    is_error: true,
                    files: vec![],
                })
                .collect();
            if !missing.is_empty() {
                match self.turns.get_mut(i + 1) {
                    // Results go before any text in a turn.
                    Some(next) => {
                        let at = next
                            .parts
                            .iter()
                            .take_while(|p| matches!(p, Part::ToolResult { .. }))
                            .count();
                        next.parts.splice(at..at, missing);
                    }
                    None => self.turns.push(Turn {
                        role: Role::User,
                        parts: missing,
                    }),
                }
            }
        }
        if let Some(Entry::Assistant { answer }) = self.entries.last_mut()
            && answer.status == Status::Working
        {
            answer.status = Status::Stopped;
            for block in &mut answer.blocks {
                if let Block::Card { card } = block {
                    card.settle(CardState::Skipped);
                }
            }
        }
    }

    fn info(&self) -> SessionInfo {
        SessionInfo {
            id: self.id.clone(),
            title: self.title.clone(),
            updated: self.updated,
        }
    }
}

/// Takes the provider's own blocks out of `turns`, which it allows only of
/// all of them.
pub fn forget_thinking(turns: &mut Vec<Turn>) {
    for turn in turns.iter_mut() {
        turn.parts.retain(|p| !matches!(p, Part::Opaque { .. }));
    }
    turns.retain(|t| !t.parts.is_empty());
}

/// Takes the files out of `turns` where `gone` says so, with its note for
/// the model in their place. Returns whether there were any.
pub fn drop_files(
    turns: &mut [Turn],
    mut gone: impl FnMut(&mut FilePart) -> Option<String>,
) -> bool {
    let mut any = false;
    for part in turns.iter_mut().flat_map(|t| &mut t.parts) {
        match part {
            Part::ToolResult { content, files, .. } => files.retain_mut(|file| match gone(file) {
                Some(note) => {
                    any = true;
                    content.push_str("\n\n");
                    content.push_str(&note);
                    false
                }
                None => true,
            }),
            Part::File { file } => {
                if let Some(note) = gone(file) {
                    any = true;
                    *part = Part::text(note);
                }
            }
            _ => {}
        }
    }
    any
}

pub struct Sessions {
    dir: PathBuf,
}

impl Sessions {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Only ids this app made: letters and digits, so they can't name
    /// another file.
    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if !plain(id) {
            return Err(format!("There's no chat {id:?}."));
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    /// Where chat `id`'s files are.
    fn files(&self, id: &str) -> Result<PathBuf, String> {
        Ok(self.path(id)?.with_extension("files"))
    }

    /// A chat to show: its files' contents aren't there.
    pub fn load(&self, id: &str) -> Result<Session, String> {
        let text = std::fs::read_to_string(self.path(id)?)
            .map_err(|_| "This chat isn't saved anymore.".to_owned())?;
        serde_json::from_str(&text).map_err(|e| format!("This chat couldn't be read: {e}"))
    }

    /// A chat to go on with, its files' contents too. One whose contents are
    /// lost is taken out, and the thinking with it, which counts only while
    /// everything before it is as it was.
    pub fn load_whole(&self, id: &str) -> Result<Session, String> {
        let mut session = self.load(id)?;
        let dir = self.files(id)?;
        let lost = drop_files(&mut session.turns, |file| {
            let data = plain(&file.key).then(|| std::fs::read_to_string(dir.join(&file.key)));
            match data {
                Some(Ok(data)) => {
                    file.data = data.into();
                    None
                }
                _ => Some(FILE_GONE.into()),
            }
        });
        if lost {
            forget_thinking(&mut session.turns);
        }
        Ok(session)
    }

    pub fn save(&self, session: &Session) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("The chat couldn't be saved: {e}");
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let path = self.path(&session.id)?;
        // The files first: the chat never names one that isn't there.
        let dir = self.files(&session.id)?;
        for file in session.turns.iter().flat_map(Turn::files) {
            let at = dir.join(&file.key);
            if plain(&file.key) && !file.data.is_empty() && !at.exists() {
                std::fs::create_dir_all(&dir)
                    .and_then(|()| write(&at, file.data.as_bytes()))
                    .map_err(failed)?;
            }
        }
        let json = serde_json::to_vec(session).map_err(|e| e.to_string())?;
        write(&path, &json).map_err(failed)
    }

    /// Where chat `id` has its copy of the file attached as `number`.
    fn copy(&self, id: &str, number: usize) -> Result<PathBuf, String> {
        Ok(self.files(id)?.join(format!("u{number}")))
    }

    /// Keeps a copy of a file attached to chat `id`.
    pub fn keep(&self, id: &str, number: usize, bytes: &[u8]) -> Result<(), String> {
        let path = self.copy(id, number)?;
        std::fs::create_dir_all(self.files(id)?)
            .and_then(|()| write(&path, bytes))
            .map_err(|e| format!("The file couldn't be added to the chat: {e}"))
    }

    pub fn kept(&self, id: &str, number: usize) -> Result<Vec<u8>, String> {
        std::fs::read(self.copy(id, number)?)
            .map_err(|_| "The chat doesn't have this file anymore.".into())
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let gone = |result: std::io::Result<()>| match result {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
        gone(std::fs::remove_file(self.path(id)?))?;
        gone(std::fs::remove_dir_all(self.files(id)?))
    }

    /// Newest first. Chats past the newest [`KEEP`] are deleted.
    pub fn list(&self) -> Vec<SessionInfo> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut sessions: Vec<SessionInfo> = dir
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter_map(|text| serde_json::from_str::<Session>(&text).ok())
            .map(|s| s.info())
            .collect();
        sessions.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
        for old in sessions.split_off(sessions.len().min(KEEP)) {
            let _ = self.delete(&old.id);
        }
        sessions
    }
}

/// Letters and digits only, so it names a file here and nowhere else.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Writes a file whole or not at all.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::DraftCard;
    use serde_json::json;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("spark-assistant-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn titles_are_the_first_question_on_one_line() {
        let s = Session::new("a1".into(), String::new(), "  What's   new\nfrom Ana? ", 1);
        assert_eq!(s.title, "What's new from Ana?");
        let long = "word ".repeat(40);
        let s = Session::new("a2".into(), String::new(), &long, 1);
        assert!(s.title.ends_with('…'));
        assert!(s.title.chars().count() <= TITLE_CHARS + 1);
    }

    #[test]
    fn rewinding_drops_only_what_came_after_the_mark() {
        let mut answer = Answer::default();
        answer.push_text("Looking. ");
        let mark = answer.mark();
        answer.push_text("Partial");
        answer.push_card(Card::Draft {
            id: "c1".into(),
            draft: DraftCard::default(),
        });
        answer.push_text("more");
        answer.rewind(&mark);
        assert_eq!(answer.text(), "Looking. ");
        assert_eq!(answer.blocks.len(), 1);

        let mut fresh = Answer::default();
        let mark = fresh.mark();
        fresh.push_text("Refused text");
        fresh.rewind(&mark);
        assert!(fresh.blocks.is_empty());
    }

    #[test]
    fn sealing_answers_dangling_tool_calls_and_skips_waiting_cards() {
        let mut s = Session::new("a3".into(), String::new(), "Archive the newsletters", 1);
        s.turns.push(Turn::user("Archive the newsletters"));
        s.turns.push(Turn {
            role: Role::Assistant,
            parts: vec![Part::ToolCall {
                id: "t1".into(),
                name: "update_emails".into(),
                input: json!({ "ids": [1], "action": "done" }),
            }],
        });
        s.entries.push(Entry::User {
            text: "Archive the newsletters".into(),
            files: Vec::new(),
        });
        s.answer().push_card(Card::Action {
            id: "t1".into(),
            title: "Mark 1 email Done".into(),
            emails: Vec::new(),
            senders: Vec::new(),
            state: CardState::Waiting,
            note: None,
            event: None,
            app: None,
        });
        s.seal();
        assert_eq!(s.turns.len(), 3);
        assert!(
            matches!(&s.turns[2].parts[0], Part::ToolResult { id, is_error: true, .. } if id == "t1")
        );
        let answer = s.answer();
        assert_eq!(answer.status, Status::Stopped);
        assert!(matches!(
            &answer.blocks[0],
            Block::Card {
                card: Card::Action {
                    state: CardState::Skipped,
                    ..
                }
            }
        ));

        // Sealing again changes nothing.
        let turns = s.turns.len();
        s.seal();
        assert_eq!(s.turns.len(), turns);
    }

    #[test]
    fn sealing_keeps_the_results_already_in() {
        let mut s = Session::new("a4".into(), String::new(), "Archive both", 1);
        s.turns.push(Turn::user("Archive both"));
        s.turns.push(Turn {
            role: Role::Assistant,
            parts: vec![
                Part::ToolCall {
                    id: "t1".into(),
                    name: "update_emails".into(),
                    input: json!({ "ids": [1], "action": "done" }),
                },
                Part::ToolCall {
                    id: "t2".into(),
                    name: "update_emails".into(),
                    input: json!({ "ids": [2], "action": "done" }),
                },
            ],
        });
        s.turns.push(Turn {
            role: Role::User,
            parts: vec![Part::ToolResult {
                id: "t1".into(),
                content: "updated".into(),
                is_error: false,
                files: vec![],
            }],
        });
        s.seal();
        assert_eq!(s.turns.len(), 3);
        assert_eq!(
            s.turns[2].parts,
            vec![
                Part::ToolResult {
                    id: "t1".into(),
                    content: "updated".into(),
                    is_error: false,
                    files: vec![],
                },
                Part::ToolResult {
                    id: "t2".into(),
                    content: "The user stopped the assistant before this ran.".into(),
                    is_error: true,
                    files: vec![],
                },
            ]
        );

        // A results turn begun but empty (the app quit mid-way) is filled in.
        s.turns[2].parts.clear();
        s.seal();
        assert_eq!(s.turns[2].parts.len(), 2);
        assert_eq!(s.turns.len(), 3);
    }

    #[test]
    fn saves_lists_and_deletes_chats_newest_first() {
        let sessions = Sessions::new(dir("store"));
        assert!(sessions.list().is_empty());
        let mut older = Session::new("s1".into(), "sys".into(), "First", 10);
        older.turns.push(Turn::user("First"));
        sessions.save(&older).unwrap();
        sessions
            .save(&Session::new("s2".into(), "sys".into(), "Second", 20))
            .unwrap();
        let listed: Vec<_> = sessions.list().into_iter().map(|s| s.title).collect();
        assert_eq!(listed, ["Second", "First"]);
        assert_eq!(sessions.load("s1").unwrap().turns, older.turns);

        assert!(sessions.load("../s1").is_err());
        assert!(sessions.delete("..").is_err());
        sessions.delete("s1").unwrap();
        sessions.delete("s1").unwrap();
        assert_eq!(sessions.list().len(), 1);
        std::fs::remove_dir_all(&sessions.dir).unwrap();
    }

    /// A chat in which the model thought, then was shown a picture.
    fn shown(id: &str) -> Session {
        let mut s = Session::new(id.into(), "sys".into(), "What's in it?", 1);
        s.files = 1;
        s.turns = vec![
            Turn::user("What's in it?"),
            Turn {
                role: Role::Assistant,
                parts: vec![
                    Part::Opaque {
                        provider: spark_ai::ProviderKind::Anthropic,
                        block: json!({ "type": "thinking" }),
                    },
                    Part::ToolCall {
                        id: "t1".into(),
                        name: "read_attachment".into(),
                        input: json!({ "id": 1, "file": 1 }),
                    },
                ],
            },
            Turn {
                role: Role::User,
                parts: vec![Part::ToolResult {
                    id: "t1".into(),
                    content: "a.png".into(),
                    is_error: false,
                    files: vec![FilePart {
                        name: "a.png".into(),
                        mime: "image/png".into(),
                        key: "f1".into(),
                        data: "QQ==".into(),
                    }],
                }],
            },
        ];
        s
    }

    fn thinks(s: &Session) -> bool {
        s.turns
            .iter()
            .flat_map(|t| &t.parts)
            .any(|p| matches!(p, Part::Opaque { .. }))
    }

    #[test]
    fn a_chats_files_are_kept_beside_it_and_go_with_it() {
        let sessions = Sessions::new(dir("files"));
        let chat = shown("s1");
        sessions.save(&chat).unwrap();
        let json = std::fs::read_to_string(sessions.dir.join("s1.json")).unwrap();
        assert!(!json.contains("QQ=="), "{json}");
        assert_eq!(sessions.load_whole("s1").unwrap().turns, chat.turns);
        assert_eq!(sessions.load_whole("s1").unwrap().files_size(), 4);
        assert_eq!(sessions.list().len(), 1);

        // One that's lost is out of the chat, and so is the thinking.
        std::fs::remove_file(sessions.dir.join("s1.files/f1")).unwrap();
        let without = sessions.load_whole("s1").unwrap();
        assert_eq!(without.turns[2].files().count(), 0);
        assert!(!thinks(&without));
        assert!(matches!(
            &without.turns[2].parts[0],
            Part::ToolResult { content, .. } if content.starts_with("a.png\n\n[This file isn't")
        ));

        sessions.save(&chat).unwrap();
        sessions.delete("s1").unwrap();
        assert_eq!(std::fs::read_dir(&sessions.dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&sessions.dir).unwrap();
    }

    #[test]
    fn a_chat_from_before_a_tool_changed_goes_on_without_its_thinking() {
        let tool = |description: &str| Tool {
            name: "read_email".into(),
            description: description.into(),
            says: false,
            input_schema: json!({ "type": "object" }),
        };
        let (old, new) = (
            tools_mark(&[tool("Reads.")]),
            tools_mark(&[tool("Reads it.")]),
        );
        assert_ne!(old, new);
        let mut chat = shown("s2");
        chat.tools = old;
        chat.resume(old);
        assert!(thinks(&chat));
        chat.resume(new);
        assert!(!thinks(&chat));
        assert_eq!((chat.tools, chat.turns.len()), (new, 3));

        // Chats saved before this was noted.
        let mut value = serde_json::to_value(shown("s3")).unwrap();
        value.as_object_mut().unwrap().remove("tools");
        let mut chat: Session = serde_json::from_value(value).unwrap();
        chat.resume(new);
        assert!(!thinks(&chat));
    }

    #[test]
    fn what_the_user_attached_is_kept_beside_the_chat() {
        let sessions = Sessions::new(dir("attached"));
        let mut s = Session::new("s1".into(), String::new(), "What's this?", 1);
        s.turns.push(Turn {
            role: Role::User,
            parts: vec![
                Part::File {
                    file: FilePart {
                        name: "photo.png".into(),
                        mime: "image/png".into(),
                        key: "f1".into(),
                        data: "QUJD".into(),
                    },
                },
                Part::text("What's this?"),
            ],
        });
        // Before the chat itself is saved.
        sessions.keep("s1", 1, b"ABC").unwrap();
        sessions.save(&s).unwrap();
        assert_eq!(sessions.kept("s1", 1).unwrap(), b"ABC");
        assert!(sessions.kept("s1", 2).is_err());
        assert_eq!(sessions.load_whole("s1").unwrap().files_size(), 4);

        std::fs::remove_file(sessions.dir.join("s1.files/f1")).unwrap();
        let without = sessions.load_whole("s1").unwrap();
        assert_eq!(without.turns[0].parts[0], Part::text(FILE_GONE));
        sessions.delete("s1").unwrap();
        assert!(sessions.kept("s1", 1).is_err());
    }

    #[test]
    fn chats_from_before_files_could_be_attached_open() {
        let entry: Entry = serde_json::from_value(json!({ "role": "user", "text": "Hi" })).unwrap();
        let files = Vec::new();
        assert_eq!(
            entry,
            Entry::User {
                text: "Hi".into(),
                files
            }
        );
    }
}
