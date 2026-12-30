//! The client side of MCP, the Model Context Protocol, over HTTP: what the
//! AI Assistant reaches the user's other apps with. Only their tools are
//! used (`client.rs`), after signing in if the app asks for that
//! (`oauth.rs`).

mod client;
pub mod oauth;
mod reach;

use std::time::Duration;

pub use client::{About, Called, Client, Picture, ToolInfo};
pub use reach::check_address;
use reqwest::redirect::Policy;

/// What an app answers a request it wants a sign-in for, or more rights than
/// the last one gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Challenge {
    /// Where it says who signs users in to it.
    pub metadata: Option<String>,
    pub scopes: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("It wants you to sign in.")]
    SignIn(Challenge),
    #[error("It couldn't be reached: {0}.")]
    Network(String),
    /// An answer that isn't MCP.
    #[error("It answered {status}{}", if .message.is_empty() { ".".into() } else { format!(": {}", .message) })]
    Http { status: u16, message: String },
    /// An error in MCP's own terms.
    #[error("{message}")]
    Rpc { code: i64, message: String },
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            return Error::Network("it took too long to answer".into());
        }
        // The innermost cause says what happened, and has no address in it.
        let mut cause: &dyn std::error::Error = &e;
        while let Some(next) = cause.source() {
            cause = next;
        }
        Error::Network(cause.to_string())
    }
}

/// How long an app has to answer.
const TIMEOUT: Duration = Duration::from_secs(90);

/// Follows a redirect only within the same site: what's sent has the user's
/// sign-in in it.
fn http() -> reqwest::Client {
    let within = Policy::custom(|attempt| {
        let from = attempt.previous().last().map(url::Url::origin);
        if attempt.previous().len() > 5 || from != Some(attempt.url().origin()) {
            return attempt.stop();
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(TIMEOUT)
        .redirect(within)
        .user_agent(concat!("spark-rs/", env!("CARGO_PKG_VERSION")))
        .build()
        .expect("the HTTP client starts")
}

/// The most of an answer that's read.
const MAX_ANSWER: usize = 8 * 1024 * 1024;

/// `text` on one line, cut to `chars`.
fn line(text: &str, chars: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(chars) {
        Some((cut, _)) => format!("{}…", words[..cut].trim_end()),
        None => words,
    }
}
