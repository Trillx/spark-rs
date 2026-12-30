//! Bring-your-own-key AI for spark-rs.
//!
//! Spark sends its AI features through Readdle's servers. spark-rs calls the
//! user's own provider instead: Anthropic's Messages API, or anything that
//! speaks OpenAI's Chat Completions API (OpenAI itself, OpenRouter, Ollama,
//! LM Studio, vLLM, …) via a custom base URL.
//!
//! [`AiClient::complete`] streams one answer. [`AiClient::converse`] is one
//! step of a conversation with tools: the caller runs the tools the model
//! asks for and calls it again with their results.

mod anthropic;
mod openai;
pub mod sse;

use std::sync::Arc;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use anthropic::{
    DEFAULT_BASE_URL as ANTHROPIC_BASE_URL, DEFAULT_MODEL as ANTHROPIC_DEFAULT_MODEL,
};
pub use openai::DEFAULT_BASE_URL as OPENAI_BASE_URL;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    Anthropic,
    /// OpenAI or any server implementing its Chat Completions API.
    OpenAiCompatible,
}

/// Reasoning effort for Anthropic models; other providers ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// Which provider to call. The API key is kept separately (in the OS
/// credential store) and handed to [`AiClient::new`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
}

impl ProviderConfig {
    pub fn anthropic() -> Self {
        Self {
            kind: ProviderKind::Anthropic,
            base_url: ANTHROPIC_BASE_URL.into(),
            model: ANTHROPIC_DEFAULT_MODEL.into(),
            effort: Some(Effort::Medium),
        }
    }

    /// OpenAI or a compatible server, e.g. `http://localhost:11434/v1` for Ollama.
    pub fn openai_compatible(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            kind: ProviderKind::OpenAiCompatible,
            base_url: base_url.into(),
            model: model.into(),
            effort: None,
        }
    }

    /// Whether PDFs can be sent as [`FilePart`]s. Of the servers with OpenAI's
    /// API, only OpenAI and OpenRouter say they take them; the others get the
    /// text instead, as it's an error to most.
    pub fn reads_pdfs(&self) -> bool {
        let base = self.base_url.trim_end_matches('/');
        self.kind == ProviderKind::Anthropic
            || base == openai::DEFAULT_BASE_URL
            || base.starts_with("https://openrouter.ai/")
    }

    /// Whether what the model writes after a tool's result comes all at once,
    /// when its turn is over. A tool that [`Tool::says`] it comes as it's written.
    pub fn holds_text(&self) -> bool {
        self.kind == ProviderKind::Anthropic
            && self.base_url.trim_end_matches('/') == ANTHROPIC_BASE_URL
            && anthropic::holds_text(&self.model)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRequest {
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub max_tokens: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    /// The model is waiting for the results of the tools it called.
    ToolUse,
    /// The provider declined. Any text streamed before this must be discarded.
    Refusal {
        category: Option<String>,
    },
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// The full answer; empty after a refusal.
    pub text: String,
    pub stop_reason: StopReason,
    pub usage: Usage,
    /// The model that answered, which can differ from the one requested
    /// after a server-side fallback.
    pub model: Option<String>,
}

/// A tool the model may call during [`AiClient::converse`].
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    /// When to call it and what it does, for the model.
    pub description: String,
    /// JSON Schema for its input object.
    pub input_schema: Value,
    /// Its input is a `text` for the user, which [`AiClient::converse`] hands
    /// over as it's written, like the text of the turn itself. For a provider
    /// that [`ProviderConfig::holds_text`]; others send it with the call.
    pub says: bool,
}

/// The `text` in the input of a call to a tool that [`Tool::says`] it, as far
/// as `input` goes: it may stop anywhere.
pub fn spoken(input: &str) -> String {
    let mut text = String::new();
    let after = |s: &'_ str, token: &str| s.trim_start().strip_prefix(token).map(str::to_owned);
    let Some(rest) = after(input, "{")
        .and_then(|s| after(&s, "\"text\""))
        .and_then(|s| after(&s, ":"))
        .and_then(|s| after(&s, "\""))
    else {
        return text;
    };
    let mut chars = rest.chars();
    let hex = |chars: &mut std::str::Chars| {
        let digits: String = chars.by_ref().take(4).collect();
        (digits.len() == 4).then(|| u32::from_str_radix(&digits, 16).unwrap_or(0xfffd))
    };
    while let Some(c) = chars.next() {
        let c = match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('b') => '\u{8}',
                Some('f') => '\u{c}',
                Some('u') => {
                    let Some(mut code) = hex(&mut chars) else {
                        break;
                    };
                    if (0xd800..0xdc00).contains(&code) {
                        // Half of a character: the other half follows.
                        let mut ahead = chars.clone();
                        match (ahead.next(), ahead.next()) {
                            (Some('\\'), Some('u')) => {
                                let Some(low) = hex(&mut ahead) else {
                                    break;
                                };
                                if (0xdc00..0xe000).contains(&low) {
                                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                                    chars = ahead;
                                }
                            }
                            (None, _) | (Some('\\'), None) => break,
                            _ => {}
                        }
                    }
                    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                }
                Some(c) => c,
                None => break,
            },
            c => c,
        };
        text.push(c);
    }
    text
}

/// A picture or a PDF for the model to look at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilePart {
    pub name: String,
    /// `image/jpeg`, `image/png`, `image/gif`, `image/webp`, or
    /// `application/pdf` for a provider that [`ProviderConfig::reads_pdfs`].
    pub mime: String,
    /// What the caller stores `data` under.
    pub key: String,
    /// Base64. Left out of a saved conversation, whose whole file would be
    /// written again with every answer.
    #[serde(skip)]
    pub data: Arc<str>,
}

impl FilePart {
    fn is_pdf(&self) -> bool {
        self.mime == "application/pdf"
    }
}

/// A piece of a [`Turn`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Part {
    Text {
        text: String,
    },
    /// A file the user sent with their message.
    File {
        file: FilePart,
    },
    /// The model asks for a tool. `input` is an object, or the text the model
    /// sent when it wasn't valid JSON (see [`Part::invalid_input`]).
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    /// What a tool call returned, sent back in the next user turn.
    ToolResult {
        id: String,
        content: String,
        is_error: bool,
        /// What it returned besides text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<FilePart>,
    },
    /// Provider content that has to go back unchanged on later requests,
    /// such as Anthropic's thinking blocks. Other providers leave it out.
    Opaque {
        provider: ProviderKind,
        block: Value,
    },
}

impl Part {
    pub fn text(text: impl Into<String>) -> Self {
        Part::Text { text: text.into() }
    }

    /// For a tool call whose input didn't parse: the error result to send
    /// back, so the model can try again.
    pub fn invalid_input(id: &str, input: &Value) -> Option<Self> {
        if input.is_object() {
            return None;
        }
        let raw = input
            .as_str()
            .map_or_else(|| input.to_string(), str::to_owned);
        Some(Part::ToolResult {
            id: id.to_owned(),
            content: serde_json::json!({ "INVALID_JSON": raw }).to_string(),
            is_error: true,
            files: Vec::new(),
        })
    }
}

/// One message of a conversation with tools.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub role: Role,
    pub parts: Vec<Part>,
}

impl Turn {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            parts: vec![Part::text(text)],
        }
    }

    /// Its text parts, joined.
    pub fn text(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The tools it calls: id, name and input.
    pub fn tool_calls(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
        self.parts.iter().filter_map(|p| match p {
            Part::ToolCall { id, name, input } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }

    /// The files the user sent in it and those its tool results carry.
    pub fn files(&self) -> impl Iterator<Item = &FilePart> {
        self.parts.iter().flat_map(|p| match p {
            Part::File { file } => std::slice::from_ref(file),
            Part::ToolResult { files, .. } => files.as_slice(),
            _ => &[],
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConversationRequest {
    pub system: Option<String>,
    /// Starts and ends with a user turn; roles alternate.
    pub turns: Vec<Turn>,
    pub tools: Vec<Tool>,
    pub max_tokens: u32,
}

/// The model's next turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// Empty after a refusal: whatever streamed before it must be discarded.
    pub turn: Turn,
    pub stop_reason: StopReason,
    pub usage: Usage,
    /// The model that answered, which can differ from the one requested.
    pub model: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("couldn't reach the AI provider: {0}")]
    Network(#[from] reqwest::Error),
    #[error("the AI provider returned HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("the AI provider reported an error: {0}")]
    Stream(String),
    #[error("unexpected response from the AI provider: {0}")]
    Protocol(String),
}

pub struct AiClient {
    http: reqwest::Client,
    config: ProviderConfig,
    api_key: Option<String>,
}

impl AiClient {
    pub fn new(config: ProviderConfig, api_key: Option<String>) -> Result<Self, AiError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("spark-rs/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            config,
            api_key,
        })
    }

    pub fn config(&self) -> &ProviderConfig {
        &self.config
    }

    /// Streams a completion, calling `on_text` with each piece of the answer
    /// as it arrives. If the result is a [`StopReason::Refusal`], whatever was
    /// already shown must be thrown away.
    pub async fn complete(
        &self,
        request: &ChatRequest,
        mut on_text: impl FnMut(&str),
    ) -> Result<Completion, AiError> {
        let key = self.api_key.as_deref();
        let (builder, mut decoder) = match self.config.kind {
            ProviderKind::Anthropic => (
                anthropic::request(&self.http, &self.config, key, request),
                Decoder::Anthropic(Default::default()),
            ),
            ProviderKind::OpenAiCompatible => (
                openai::request(&self.http, &self.config, key, request),
                Decoder::OpenAi(Default::default()),
            ),
        };
        stream(builder, |event| {
            if let Some(text) = decoder.handle(event)? {
                on_text(&text);
            }
            Ok(())
        })
        .await?;
        decoder.finish()
    }

    /// Streams the model's next turn of a conversation with tools, calling
    /// `on_text` with each piece of its text. When it stops for
    /// [`StopReason::ToolUse`], run its tool calls and call this again with
    /// the reply's turn and a user turn of their results appended. After a
    /// refusal the streamed text must be thrown away.
    pub async fn converse(
        &self,
        request: &ConversationRequest,
        mut on_text: impl FnMut(&str),
    ) -> Result<Reply, AiError> {
        let key = self.api_key.as_deref();
        match self.config.kind {
            ProviderKind::Anthropic => {
                let mut decoder = anthropic::TurnDecoder::new(&request.tools);
                let builder =
                    anthropic::conversation_request(&self.http, &self.config, key, request);
                stream(builder, |event| {
                    if let Some(text) = decoder.handle(event)? {
                        on_text(&text);
                    }
                    Ok(())
                })
                .await?;
                decoder.finish()
            }
            ProviderKind::OpenAiCompatible => {
                let mut decoder = openai::TurnDecoder::default();
                let builder = openai::conversation_request(&self.http, &self.config, key, request);
                stream(builder, |event| {
                    if let Some(text) = decoder.handle(event)? {
                        on_text(&text);
                    }
                    Ok(())
                })
                .await?;
                decoder.finish()
            }
        }
    }

    /// Model ids the provider offers, for the settings picker.
    pub async fn list_models(&self) -> Result<Vec<String>, AiError> {
        let key = self.api_key.as_deref();
        let builder = match self.config.kind {
            ProviderKind::Anthropic => anthropic::models_request(&self.http, &self.config, key),
            ProviderKind::OpenAiCompatible => openai::models_request(&self.http, &self.config, key),
        };
        let body: serde_json::Value = check_status(builder.send().await?).await?.json().await?;
        let models = body["data"]
            .as_array()
            .ok_or_else(|| AiError::Protocol("model list has no `data` array".into()))?;
        // Other OpenAI-compatible servers list only what they can chat with.
        let openai_api = self.config.kind == ProviderKind::OpenAiCompatible
            && self.config.base_url.trim_end_matches('/') == openai::DEFAULT_BASE_URL;
        Ok(models
            .iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| !openai_api || openai::is_chat_model(id))
            .map(str::to_owned)
            .collect())
    }
}

enum Decoder {
    Anthropic(anthropic::Decoder),
    OpenAi(openai::Decoder),
}

impl Decoder {
    fn handle(&mut self, event: &sse::Event) -> Result<Option<String>, AiError> {
        match self {
            Decoder::Anthropic(d) => d.handle(event),
            Decoder::OpenAi(d) => d.handle(event),
        }
    }

    fn finish(self) -> Result<Completion, AiError> {
        match self {
            Decoder::Anthropic(d) => d.finish(),
            Decoder::OpenAi(d) => d.finish(),
        }
    }
}

/// Sends `builder` and hands each server-sent event to `handle`.
async fn stream(
    builder: reqwest::RequestBuilder,
    mut handle: impl FnMut(&sse::Event) -> Result<(), AiError>,
) -> Result<(), AiError> {
    let response = check_status(builder.send().await?).await?;
    let mut parser = sse::Parser::default();
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        for event in parser.push(&chunk?) {
            handle(&event)?;
        }
    }
    Ok(())
}

/// Both APIs report failures as `{"error": {"message": …}}`.
async fn check_status(response: reqwest::Response) -> Result<reqwest::Response, AiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(500).collect());
    Err(AiError::Http {
        status: status.as_u16(),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_tool_says_is_read_from_input_cut_off_anywhere() {
        let said = "Zoë said \"yes\":\n\n- C:\\tmp\t€5 🎉 \u{1}\n- a/b";
        let plain = serde_json::json!({ "text": said }).to_string();
        // The same, with everything that can be written as a code.
        let mut coded = String::from("{ \"text\" : \"");
        for unit in said.encode_utf16() {
            coded.push_str(&format!("\\u{unit:04x}"));
        }
        coded.push_str("\" }");
        for input in [plain, coded] {
            assert_eq!(spoken(&input), said);
            let mut last = String::new();
            for (at, _) in input.char_indices() {
                let now = spoken(&input[..at]);
                assert!(said.starts_with(&now), "{now:?} at {at}");
                assert!(now.starts_with(&last), "{now:?} after {last:?}");
                last = now;
            }
        }
        for nothing in [
            "",
            "{",
            "{\"text",
            "{\"text\":",
            "{}",
            "[1]",
            "{\"other\": \"x\"}",
        ] {
            assert_eq!(spoken(nothing), "");
        }
        // Half of a character with no other half.
        assert_eq!(spoken(r#"{"text":"a\ud83c b"}"#), "a\u{fffd} b");
    }

    #[test]
    fn only_anthropic_itself_holds_text() {
        let config = |kind, base_url: &str| ProviderConfig {
            kind,
            base_url: base_url.into(),
            model: "claude-opus-5-6".into(),
            effort: None,
        };
        assert!(config(ProviderKind::Anthropic, "https://api.anthropic.com/").holds_text());
        assert!(!config(ProviderKind::Anthropic, "http://localhost:4000").holds_text());
        assert!(
            !config(
                ProviderKind::OpenAiCompatible,
                "https://openrouter.ai/api/v1"
            )
            .holds_text()
        );
    }

    #[test]
    fn pdfs_go_only_to_providers_that_take_them() {
        assert!(ProviderConfig::anthropic().reads_pdfs());
        for (base, reads) in [
            ("https://api.openai.com/v1/", true),
            ("https://openrouter.ai/api/v1", true),
            ("http://localhost:11434/v1", false),
            ("https://openrouter.ai.example/v1", false),
        ] {
            let config = ProviderConfig::openai_compatible(base, "m");
            assert_eq!(config.reads_pdfs(), reads, "{base}");
        }
    }

    #[test]
    fn a_saved_result_leaves_its_files_contents_out() {
        let part = Part::ToolResult {
            id: "t1".into(),
            content: "Read.".into(),
            is_error: false,
            files: vec![FilePart {
                name: "a.png".into(),
                mime: "image/png".into(),
                key: "1".into(),
                data: "QQ==".into(),
            }],
        };
        let saved = serde_json::to_string(&part).unwrap();
        assert!(!saved.contains("QQ=="), "{saved}");
        let Part::ToolResult { files, .. } = serde_json::from_str(&saved).unwrap() else {
            panic!("not a result");
        };
        assert_eq!((files[0].key.as_str(), &*files[0].data), ("1", ""));
        // Chats saved before results had files.
        let old = r#"{"type":"toolResult","id":"t1","content":"x","isError":false}"#;
        assert_eq!(
            serde_json::to_string(&serde_json::from_str::<Part>(old).unwrap()).unwrap(),
            old
        );
    }
}
