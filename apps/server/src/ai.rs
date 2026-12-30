//! The AI Assistant on phones. The server asks the user's AI provider, with
//! a key the user gave it, and writes the answers: one goes on while the
//! phone that asked is asleep, and any of the user's phones can show it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{Stream, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use spark_ai::{AiClient, Effort, ProviderConfig};
use spark_alerts::NotifyFor;
use spark_assistant::errors::{describe, redact};
use spark_assistant::settings::{AiSettings, Preset};
use spark_assistant::{
    Answer, App, AppAnswer, Assistant, Attach, Block, Card, CardState, ConnectedApp, Question,
    Screen, Status, clock::Tz,
};
use spark_mail::Engine;
use spark_mail::calendar::OwnZone;
use spark_store::AccountKind;
use tokio::sync::watch;

use crate::files::Secrets;
use crate::push::Note;
use crate::sync::{Server, short_note};
use crate::zone;

/// How long a phone that's shown an answer goes without hearing anything, so
/// it can tell a slow answer from a lost connection.
pub const BEAT: Duration = Duration::from_secs(10);
/// How long what's written is gathered before it goes to a phone.
const GATHER: Duration = Duration::from_millis(40);

const PRESETS: [Preset; 3] = [Preset::Anthropic, Preset::OpenAi, Preset::Custom];

/// Where the chats are kept, in the data folder.
fn chats(data: &Path) -> PathBuf {
    data.join("assistant")
}

pub fn forget_chats(data: &Path) {
    let _ = std::fs::remove_dir_all(chats(data));
}

pub struct Ai {
    pub assistant: Arc<Assistant>,
    /// The folder `ai.json` is in.
    data: PathBuf,
    secrets: Arc<Secrets>,
    /// The answers being written, by their chats: how many times each has
    /// changed. A channel closes when its answer ends.
    writing: Mutex<HashMap<String, watch::Receiver<u64>>>,
    /// The chats left before their answer was there, with the device to
    /// notify of it.
    away: Mutex<HashMap<String, u32>>,
}

/// The provider as the app sets it up.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    preset: Preset,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    model: String,
    effort: Option<Effort>,
    /// Without one the saved one stays, and an empty one deletes it.
    key: Option<String>,
}

/// A question from a phone.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    /// The chat it goes on with, or a new one.
    chat: Option<String>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    files: Vec<PhoneFile>,
    /// The email it's about.
    email: Option<i64>,
    /// The phone's time zone, by its IANA name.
    #[serde(default)]
    zone: String,
}

/// A file to go with a question. Unlike the desktop app, a phone can't name
/// a file of the computer the assistant is on.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum PhoneFile {
    /// One it uploaded, by its name in `Uploads`.
    Upload { path: String, name: String },
    /// Attachment `index` of an email.
    Email { email: i64, index: usize },
}

/// Why a question wasn't taken, in words for the user.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// The provider isn't set up.
    NotSetUp(String),
    Failed(String),
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

fn key_name(preset: Preset) -> String {
    format!("ai-key:{}", preset.id())
}

impl Ai {
    pub fn open(data: &Path, secrets: Arc<Secrets>) -> Self {
        Self {
            assistant: Arc::new(Assistant::new(chats(data))),
            data: data.to_owned(),
            secrets,
            writing: Mutex::default(),
            away: Mutex::default(),
        }
    }

    fn key(&self, preset: Preset) -> Result<Option<String>, String> {
        self.secrets
            .get(&key_name(preset))
            .map_err(|_| "The saved API key can't be read. Add it again in Settings → AI.".into())
    }

    fn settings(&self) -> Result<AiSettings, String> {
        Ok(AiSettings::load(&self.data)?.unwrap_or_else(|| AiSettings {
            preset: Preset::Anthropic,
            config: Preset::Anthropic.defaults(),
        }))
    }

    /// The settings for the app: of the keys, only which there are.
    pub fn view(&self) -> Result<Value, String> {
        let AiSettings { preset, config } = self.settings()?;
        let keys = PRESETS.map(|p| (p.id().to_owned(), json!(matches!(self.key(p), Ok(Some(_))))));
        let missing = self.client(true).err().map(|why| match why {
            Refused::NotSetUp(why) | Refused::Failed(why) => why,
        });
        Ok(json!({
            "preset": preset, "baseUrl": config.base_url, "model": config.model,
            "effort": config.effort, "keys": Value::Object(keys.into_iter().collect()),
            "missing": missing,
        }))
    }

    pub fn set_up(&self, new: Setup) -> Result<(), String> {
        let defaults = new.preset.defaults();
        let model = match new.model.trim() {
            "" => defaults.model,
            model => model.to_owned(),
        };
        let config = new.preset.normalize(ProviderConfig {
            kind: defaults.kind,
            base_url: new.base_url,
            model,
            effort: new.effort,
        })?;
        if let Some(key) = new.key {
            self.secrets
                .set(&key_name(new.preset), key.trim())
                .map_err(|e| format!("{e:#}"))?;
        }
        let settings = AiSettings {
            preset: new.preset,
            config,
        };
        settings.save(&self.data)
    }

    /// The provider and its key, if nothing is missing.
    fn provider(&self, need_model: bool) -> Result<(ProviderConfig, Option<String>), Refused> {
        let settings = self.settings()?;
        let key = self.key(settings.preset)?;
        match settings.missing(key.is_some(), need_model) {
            Some(missing) => Err(Refused::NotSetUp(missing)),
            None => Ok((settings.config, key)),
        }
    }

    /// Whether it can be asked something.
    pub fn ready(&self) -> bool {
        self.provider(true).is_ok()
    }

    /// The provider, with its key so that can be kept out of what the user reads.
    pub fn client(&self, need_model: bool) -> Result<(AiClient, Option<String>), Refused> {
        let (config, key) = self.provider(need_model)?;
        let client = AiClient::new(config, key.clone()).map_err(|e| describe(&e))?;
        Ok((client, key))
    }

    /// `client` for what the user waits for and takes little thinking.
    pub fn quick_client(&self) -> Result<(AiClient, Option<String>), Refused> {
        let (mut config, key) = self.provider(true)?;
        // Not every model takes an effort.
        config.effort = config.effort.map(|_| Effort::Low);
        let client = AiClient::new(config, key.clone()).map_err(|e| describe(&e))?;
        Ok((client, key))
    }

    /// The models the provider has, which also proves the key works.
    pub async fn models(&self) -> Result<Vec<String>, Refused> {
        let (client, key) = self.client(false)?;
        let models = client.list_models().await;
        let mut models = models.map_err(|e| redact(describe(&e), key.as_deref()))?;
        models.sort();
        models.dedup();
        Ok(models)
    }

    /// `device` no longer shows `chat`, whose answer it should be notified
    /// of, until it asks for it again.
    pub fn leave(&self, chat: &str, device: u32) {
        let writing = self.writing.lock().unwrap();
        if writing.get(chat).is_some_and(|w| w.has_changed().is_ok()) {
            self.away.lock().unwrap().insert(chat.to_owned(), device);
        }
    }

    /// The device that left `chat` and what to notify it of, once.
    fn for_who_left(&self, chat: &str) -> Option<(u32, Note)> {
        let mut away = self.away.lock().unwrap();
        let device = *away.get(chat)?;
        let note = note(chat, &self.assistant.latest(chat).ok()?.1)?;
        away.remove(chat);
        Some((device, note))
    }
}

/// An answer as a phone has it, so it's told only what's new.
struct Told {
    server: Arc<Server>,
    chat: String,
    /// Changes with the answer, and closes when that ends.
    changes: Option<watch::Receiver<u64>>,
    entries: usize,
    answer: Answer,
}

impl Told {
    fn whole(&self) -> String {
        format!(
            "{}\n",
            json!({"entries": self.entries, "answer": self.answer})
        )
    }

    /// What to tell next, once there is something.
    async fn next(&mut self) -> Option<String> {
        loop {
            let changes = self.changes.as_mut()?;
            match tokio::time::timeout(BEAT, changes.changed()).await {
                Err(_) => return Some("\n".into()),
                Ok(Ok(())) => tokio::time::sleep(GATHER).await,
                Ok(Err(_)) => self.changes = None,
            }
            let (entries, answer) = self.server.ai.assistant.latest(&self.chat).ok()?;
            if (entries, &answer) == (self.entries, &self.answer) {
                continue;
            }
            let more = added(&self.answer, &answer).filter(|_| entries == self.entries);
            let more = more.map(|text| format!("{}\n", json!({"text": text})));
            (self.entries, self.answer) = (entries, answer);
            return Some(more.unwrap_or_else(|| self.whole()));
        }
    }
}

/// The text that makes `new` of `old`, if that's all there is to it.
fn added<'a>(old: &Answer, new: &'a Answer) -> Option<&'a str> {
    let (Block::Text { text: was }, before) = old.blocks.split_last()? else {
        return None;
    };
    let (Block::Text { text: is }, still) = new.blocks.split_last()? else {
        return None;
    };
    let same = before == still
        && (&old.steps, &old.emails, &old.files) == (&new.steps, &new.emails, &new.files)
        && (old.status, &old.message) == (new.status, &new.message);
    is.strip_prefix(was.as_str()).filter(|_| same)
}

/// The notification for an answer that's there, or that waits for the user.
fn note(chat: &str, answer: &Answer) -> Option<Note> {
    let asks = answer.blocks.iter().find_map(|block| match block {
        Block::Card {
            card: Card::Action { title, state, .. },
        } if *state == CardState::Waiting => Some(title),
        _ => None,
    });
    let (title, text) = match (asks, answer.status) {
        (Some(asks), _) => ("The assistant needs your OK", asks.clone()),
        (None, Status::Working | Status::Stopped) => return None,
        (None, Status::Failed | Status::Refused) => (
            "The assistant couldn't answer",
            answer.message.clone().unwrap_or_default(),
        ),
        (None, Status::Done | Status::Truncated) => {
            let texts = answer.blocks.iter().filter_map(|block| match block {
                Block::Text { text } => Some(plain(text)),
                Block::Card { .. } => None,
            });
            (
                "The assistant answered",
                texts.collect::<Vec<_>>().join(" "),
            )
        }
    };
    Some(short_note(title, text.trim(), format!("chat-{chat}")))
}

/// An answer's text without its citations (`[[12]]`) and Markdown marks.
fn plain(text: &str) -> String {
    let mut parts = text.split("[[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        plain.truncate(plain.trim_end().len());
        plain.push_str(part.split_once("]]").map_or("", |(_, after)| after));
    }
    let lines = plain
        .lines()
        .map(|line| line.trim_start_matches(['#', ' ']));
    let lines = lines.filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\n").replace(['*', '`'], "")
}

/// How soon a device that's awake asks for the answer to its question.
const ASKS_WITHIN: Duration = Duration::from_secs(3);

/// What the assistant needs from the server.
struct Phone {
    server: Arc<Server>,
    /// The phone's, for events.
    zone: Option<Tz>,
}

impl App for Phone {
    fn engine(&self) -> &Engine {
        &self.server.engine
    }

    async fn load_body(&self, email: i64) -> Result<(), String> {
        let fetched = self.server.engine.fetch_body(email).await;
        fetched.map(drop).map_err(|e| e.to_string())
    }

    /// The change goes to the mail servers. The phone that approved it asks
    /// for the lists itself.
    fn mail_changed(&self) {
        self.server.push_all_soon();
    }

    fn zone(&self, kind: AccountKind) -> OwnZone {
        zone::own(self.zone, kind)
    }

    fn apps(&self) -> Vec<ConnectedApp> {
        self.server.connections.apps()
    }

    async fn ask_app(&self, app: &str, tool: &str, input: &Value) -> Result<AppAnswer, String> {
        self.server.connections.run(app, tool, input).await
    }
}

impl Server {
    /// The last answer in `chat` as it's written, until it's done: lines of
    /// JSON with the whole of it (`entries`, how many the chat has, and
    /// `answer`), or the `text` that goes on where its last text ended.
    pub fn answer_live(
        self: &Arc<Self>,
        chat: String,
    ) -> Result<impl Stream<Item = String> + use<>, String> {
        self.ai.away.lock().unwrap().remove(&chat);
        // Before the answer, which may be newer.
        let changes = self.ai.writing.lock().unwrap().get(&chat).cloned();
        let (entries, answer) = self.ai.assistant.latest(&chat)?;
        let told = Told {
            server: self.clone(),
            chat,
            changes,
            entries,
            answer,
        };
        Ok(stream::unfold((told, true), async |(mut told, first)| {
            let line = if first {
                told.whole()
            } else {
                told.next().await?
            };
            Some((line, (told, false)))
        }))
    }

    /// Asks the assistant for `device`, and returns the chat's id at once.
    /// `answer_live` has the answer as it's written.
    pub async fn ask_assistant(
        self: &Arc<Self>,
        asked: Asked,
        device: u32,
    ) -> Result<String, Refused> {
        let (client, key) = self.ai.client(true)?;
        self.connections.keep_read();
        let files = asked.files.into_iter().map(|file| match file {
            PhoneFile::Email { email, index } => Ok(Attach::Email { email, index }),
            PhoneFile::Upload { path, name } => match self.uploads.read(&path) {
                Some(bytes) => Ok(Attach::Pasted {
                    name,
                    data: STANDARD.encode(bytes),
                }),
                None => Err(format!("{name} is no longer here. Attach it again.")),
            },
        });
        // One this server doesn't know leaves it with its own.
        let zone = asked.zone.parse::<Tz>().ok();
        let question = Question {
            session: asked.chat,
            text: asked.text,
            files: files.collect::<Result<_, _>>()?,
            screen: Screen {
                open_email: asked.email,
            },
            zone,
        };
        let (change, changes) = watch::channel(0);
        let emit = move |_| change.send_modify(|n| *n += 1);
        let ai = &self.ai;
        let phone = Phone {
            server: self.clone(),
            zone,
        };
        let chat = ai.assistant.ask(phone, client, key, question, emit).await?;
        let mut writing = ai.writing.lock().unwrap();
        writing.retain(|_, changes| changes.has_changed().is_ok());
        writing.insert(chat.clone(), changes.clone());
        drop(writing);
        // Until it asks for the answer: it may be asleep before it can.
        ai.away.lock().unwrap().insert(chat.clone(), device);
        tokio::spawn(self.clone().tell_as_it_ends(chat.clone(), changes));
        Ok(chat)
    }

    /// Notifies the device that asked in `chat`, if it was left before its
    /// answer was there. `changes` ends with the answer.
    async fn tell_as_it_ends(self: Arc<Self>, chat: String, mut changes: watch::Receiver<u64>) {
        tokio::time::sleep(ASKS_WITHIN).await;
        loop {
            let ended = changes.changed().await.is_err();
            if let Some((device, note)) = self.ai.for_who_left(&chat)
                && self.settings().is_ok_and(|s| s.notify != NotifyFor::Off)
                && let Err(e) = self.notify_one(device, &note).await
            {
                eprintln!("spark-server: notifying of an answer: {e:#}");
            }
            if ended {
                self.ai.away.lock().unwrap().remove(&chat);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_told_the_text_that_was_added() {
        let text = |text: &str| Block::Text { text: text.into() };
        let old = Answer {
            blocks: vec![text("Two emails"), text("need")],
            ..Default::default()
        };
        let with = |blocks: &[&str]| Answer {
            blocks: blocks.iter().map(|t| text(t)).collect(),
            ..old.clone()
        };
        let more = with(&["Two emails", "need you."]);
        assert_eq!(added(&old, &more), Some(" you."));
        // Anything else takes the whole answer.
        assert_eq!(added(&old, &with(&["Two emails", "want"])), None);
        assert_eq!(added(&old, &with(&["2 emails", "need you"])), None);
        assert_eq!(added(&old, &with(&["Two emails", "need", "you"])), None);
        let step = Answer {
            steps: vec!["Searching your mail".into()],
            ..more.clone()
        };
        assert_eq!(added(&old, &step), None);
        let done = Answer {
            status: Status::Done,
            ..more
        };
        assert_eq!(added(&old, &done), None);
        assert_eq!(added(&Answer::default(), &old), None);
    }

    #[test]
    fn an_answer_notifies_once_its_there_or_needs_the_user() {
        let text = |text: &str| Block::Text { text: text.into() };
        let mut answer = Answer {
            blocks: vec![text(
                "# Two emails\n\n- **Ana** asks about lunch [[12, 13]].",
            )],
            ..Default::default()
        };
        assert_eq!(note("c1", &answer), None, "it's being written");
        answer.status = Status::Done;
        let told = note("c1", &answer).unwrap();
        assert_eq!(told.body, "Two emails\n- Ana asks about lunch.");
        assert_eq!(told.tag, "chat-c1");

        let card = |state| Card::Action {
            id: "a".into(),
            title: "Mark 3 emails Done".into(),
            emails: Vec::new(),
            senders: Vec::new(),
            state,
            note: None,
            event: None,
            app: None,
        };
        answer.status = Status::Working;
        answer.blocks.push(Block::Card {
            card: card(CardState::Waiting),
        });
        let told = note("c1", &answer).unwrap();
        assert_eq!(told.body, "Mark 3 emails Done");
        answer.blocks.push(text("Marked."));
        answer.blocks[1] = Block::Card {
            card: card(CardState::Done),
        };
        assert_eq!(note("c1", &answer), None);

        answer.status = Status::Failed;
        answer.message = Some("The key was refused.".into());
        let told = note("c1", &answer).unwrap();
        assert_eq!(told.title, "The assistant couldn't answer");
        assert_eq!(told.body, "The key was refused.");
        answer.status = Status::Stopped;
        assert_eq!(note("c1", &answer), None, "the user did that");
    }
}
