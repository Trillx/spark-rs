//! Mail backends for spark-rs: IMAP/SMTP (Gmail with a Google sign-in or an
//! app password, or any server) and Microsoft Graph (Microsoft 365 with OAuth), feeding the same
//! store. `engine` ties them together for the apps.

pub mod answer;
pub mod attachment;
pub mod cache;
pub mod calendar;
pub mod draft;
pub mod drafts;
pub mod engine;
pub mod google;
mod google_calendar;
pub mod graph;
pub mod imap;
pub mod invite;
pub mod labels;
pub mod oauth;
pub mod parse;
pub mod recurrence;
pub mod search;
pub mod sending;
pub mod sign_in_code;
pub mod signature;
pub mod smtp;
pub mod template;
pub mod tls;
pub mod trackers;
pub mod unsubscribe;
pub mod utf7;

use std::fmt::Display;

use serde::{Deserialize, Serialize};

pub use engine::{
    AccountConfig, CalendarStatus, CutShort, Engine, OwnDraft, QueuedChange, Round, Secrets, Watch,
};

/// How many messages further back the inbox or a folder reaches each time
/// the user scrolls to the end of its list, as in Spark.
pub const OLDER_STEP: usize = 100;

/// The folder mail from blocked senders goes to, named as Spark names it.
pub const BLOCKED: &str = "Blocked";

/// Errors are phrased for the user; they never contain passwords or tokens.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server rejected the sign-in.
    #[error("{0}")]
    Auth(String),
    #[error("Couldn't reach {host}: {detail}")]
    Network { host: String, detail: String },
    #[error("{0}")]
    Server(String),
    #[error("Local storage failed: {0}")]
    Store(#[from] spark_store::Error),
    /// Bad input or settings, e.g. an invalid address.
    #[error("{0}")]
    Config(String),
    #[error("The message no longer exists on the server.")]
    Gone,
    /// The server's certificate isn't trusted; the user may trust it anyway
    /// (`Engine::trust_certificate`).
    #[error("The security certificate of {} isn't trusted: {}.", .0.host, .0.reason)]
    Certificate(Box<Untrusted>),
}

/// One of an IMAP account's two servers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Service {
    Imap,
    Smtp,
}

/// A server certificate the system doesn't trust.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Untrusted {
    pub service: Service,
    pub host: String,
    /// The certificate's SHA-256 (`tls::fingerprint`), which trusting it records.
    pub fingerprint: String,
    /// Why the system refused it, e.g. "it has expired".
    pub reason: String,
}

/// What an IMAP or SMTP server is signed in to with.
#[derive(Clone)]
pub enum Credential {
    Password(String),
    /// An OAuth access token (`google`), presented with XOAUTH2.
    Token(String),
}

impl From<&str> for Credential {
    fn from(password: &str) -> Self {
        Self::Password(password.to_owned())
    }
}

impl From<&String> for Credential {
    fn from(password: &String) -> Self {
        Self::Password(password.clone())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub(crate) fn network(host: &str, detail: impl Display) -> Self {
        Self::Network {
            host: host.to_owned(),
            detail: detail.to_string(),
        }
    }

    /// The server turned a connection away for having too many open, as in
    /// Gmail's "Too many simultaneous connections".
    pub fn is_connection_limit(&self) -> bool {
        let text = match self {
            Self::Auth(text) | Self::Server(text) => text,
            Self::Network { detail, .. } => detail,
            _ => return false,
        }
        .to_lowercase();
        [
            "too many simultaneous connections",
            "too many connections",
            "maximum number of connections",
            "connection limit",
            "[limit]",
        ]
        .iter()
        .any(|phrase| text.contains(phrase))
    }
}

/// The IMAP server, where an error doesn't know its name.
const MAIL_SERVER: &str = "the mail server";

/// A connection lost, reset or timed out is a network failure, as being
/// offline makes one: what needed it is tried again later, as when the
/// server can't be reached at all. An answer that can't be read isn't.
impl From<async_imap::error::Error> for Error {
    fn from(e: async_imap::error::Error) -> Self {
        use async_imap::error::Error as E;
        match e {
            E::No(text) | E::Bad(text) => Self::Server(format!("The mail server said: {text}")),
            E::ConnectionLost => Self::network(MAIL_SERVER, "it closed the connection"),
            E::Io(e) => e.into(),
            other => Self::Server(format!(
                "The mail server sent something unexpected ({other})."
            )),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        // How async-imap fails on an answer it can't read (`imap::cannot_read`).
        if e.kind() == std::io::ErrorKind::Other {
            return Self::Server(format!("Connection problem: {e}"));
        }
        Self::network(MAIL_SERVER, e)
    }
}
