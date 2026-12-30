//! Google sign-in for Gmail: OAuth 2.0 with PKCE in the system browser
//! (`oauth::code_from_browser`), whose access tokens open Gmail's IMAP and
//! SMTP servers in place of a password.
//!
//! It takes an OAuth client of the "Desktop app" type from a Google Cloud
//! project. A build has its own when it's compiled with
//! `SPARK_GOOGLE_CLIENT_ID` and `SPARK_GOOGLE_CLIENT_SECRET`; without them,
//! the user can enter one. Google gives desktop clients a secret, but doesn't
//! count on it staying one: anyone with the app has it.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

use crate::oauth::{self, Tokens};
use crate::{Error, Result};

/// The scope Gmail's IMAP and SMTP need.
const MAIL_SCOPE: &str = "https://mail.google.com/";
/// The user's calendars, and reading and changing their events.
const CALENDAR_SCOPES: [&str; 2] = [
    "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
    "https://www.googleapis.com/auth/calendar.events",
];

const SIGN_IN_AGAIN: &str =
    "Google needs you to sign in again. Open Settings → Accounts, and choose Sign in again.";

/// A Google Cloud OAuth client.
#[derive(Clone, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub secret: String,
}

impl Client {
    pub fn new(id: &str, secret: &str) -> Result<Self> {
        let (id, secret) = (id.trim(), secret.trim());
        let name = id.strip_suffix(".apps.googleusercontent.com");
        if !name.is_some_and(|n| {
            !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        }) {
            return Err(Error::Config(
                "Enter the client ID from Google Cloud. It ends in .apps.googleusercontent.com."
                    .into(),
            ));
        }
        if secret.is_empty() {
            return Err(Error::Config(
                "Enter the client secret from Google Cloud.".into(),
            ));
        }
        Ok(Self {
            id: id.to_owned(),
            secret: secret.to_owned(),
        })
    }

    /// The client this build came with, if any.
    pub fn built_in() -> Option<Self> {
        Self::new(
            option_env!("SPARK_GOOGLE_CLIENT_ID")?,
            option_env!("SPARK_GOOGLE_CLIENT_SECRET")?,
        )
        .ok()
    }
}

/// Google's sign-in page and token service, or a stand-in's in tests.
#[derive(Clone)]
pub struct Endpoints {
    pub authorize: String,
    pub token: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
        }
    }
}

/// Who signed in.
#[derive(Debug, PartialEq, Eq, Deserialize)]
pub struct Person {
    pub email: String,
    #[serde(default)]
    pub name: String,
}

/// A finished sign-in.
pub struct SignedIn {
    pub tokens: Tokens,
    pub person: Person,
    /// With the calendar, which people can leave out on Google's page.
    pub calendar: bool,
}

/// Opens Google's sign-in page and waits for the browser to come back.
/// `login_hint` suggests the account. Dropping the future cancels it.
pub async fn sign_in(
    at: &Endpoints,
    client: &Client,
    login_hint: Option<&str>,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
) -> Result<SignedIn> {
    let scopes = format!(
        "openid email profile {MAIL_SCOPE} {}",
        CALENDAR_SCOPES.join(" ")
    );
    let mut params = vec![
        ("client_id", client.id.as_str()),
        ("scope", scopes.as_str()),
        ("access_type", "offline"),
        // `consent`, as Google only gives a refresh token with it to someone
        // who has signed in with this client before.
        ("prompt", "select_account consent"),
    ];
    if let Some(hint) = login_hint {
        params.push(("login_hint", hint));
    }
    let code = oauth::code_from_browser(&at.authorize, &params, open_browser).await?;
    let answer = token_request(
        at,
        client,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code.code),
            ("redirect_uri", &code.redirect_uri),
            ("code_verifier", &code.verifier),
        ],
    )
    .await?;
    // Google lets people leave out a permission on its page.
    let granted = |scope: &str| answer.scope.split_whitespace().any(|s| s == scope);
    if !granted(MAIL_SCOPE) {
        return Err(Error::Auth(
            "Google signed you in without access to your mail. Try again, and tick the box for Gmail."
                .into(),
        ));
    }
    let person = answer
        .id_token
        .as_deref()
        .and_then(person)
        .ok_or_else(|| Error::Server("Google didn't say whose account this is.".into()))?;
    Ok(SignedIn {
        calendar: CALENDAR_SCOPES.into_iter().all(granted),
        tokens: answer.tokens,
        person,
    })
}

/// Trades a refresh token for a new access token.
pub async fn refresh(at: &Endpoints, client: &Client, refresh_token: &str) -> Result<Tokens> {
    let grant = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ];
    Ok(token_request(at, client, &grant).await?.tokens)
}

/// The claims of an ID token. Its signature isn't checked: it came straight
/// from Google, over TLS.
fn person(id_token: &str) -> Option<Person> {
    let claims = URL_SAFE_NO_PAD.decode(id_token.split('.').nth(1)?).ok()?;
    let person: Person = serde_json::from_slice(&claims).ok()?;
    person.email.contains('@').then_some(person)
}

struct Answer {
    tokens: Tokens,
    scope: String,
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    #[serde(default)]
    scope: String,
    id_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

async fn token_request(at: &Endpoints, client: &Client, grant: &[(&str, &str)]) -> Result<Answer> {
    let mut form = vec![
        ("client_id", client.id.as_str()),
        ("client_secret", client.secret.as_str()),
    ];
    form.extend_from_slice(grant);
    let network = |e| Error::network("oauth2.googleapis.com", e);
    let response = crate::graph::http()
        .post(&at.token)
        .form(&form)
        .send()
        .await
        .map_err(network)?;
    // Google being down isn't the sign-in ending: it's tried again.
    if response.status().is_server_error() {
        return Err(Error::network("oauth2.googleapis.com", response.status()));
    }
    let body: TokenResponse = response
        .json()
        .await
        .map_err(|e| Error::Server(format!("Google sent an unexpected reply: {e}")))?;
    if let Some(access_token) = body.access_token {
        return Ok(Answer {
            tokens: Tokens {
                access_token,
                refresh_token: body.refresh_token,
                expires_at: spark_store::now_ms() + body.expires_in.unwrap_or(3600) * 1000,
            },
            scope: body.scope,
            id_token: body.id_token,
        });
    }
    Err(Error::Auth(match body.error.as_deref() {
        // The access was taken back, the password changed, or it wasn't used
        // for months.
        Some("invalid_grant") => SIGN_IN_AGAIN.into(),
        Some("invalid_client" | "unauthorized_client") => {
            "Google doesn't know that client ID and secret. Check them in Google Cloud.".into()
        }
        _ => body
            .error_description
            .or(body.error)
            .unwrap_or_else(|| "Google didn't return a token.".into()),
    }))
}

/// The saved sign-in is gone.
pub(crate) fn signed_out() -> Error {
    Error::Auth(SIGN_IN_AGAIN.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clients_are_checked() {
        assert!(Client::new(" 12-ab.apps.googleusercontent.com ", " s ").is_ok());
        for (id, secret) in [
            ("", "s"),
            ("12-ab", "s"),
            (".apps.googleusercontent.com", "s"),
            ("a/b.apps.googleusercontent.com", "s"),
            ("12-ab.apps.googleusercontent.com", " "),
        ] {
            assert!(Client::new(id, secret).is_err(), "{id} {secret}");
        }
    }

    #[test]
    fn the_id_token_says_who_signed_in() {
        let token = |claims: &str| format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims));
        assert_eq!(
            person(&token(r#"{"email":"ana@example.com","name":"Ana Ruiz"}"#)),
            Some(Person {
                email: "ana@example.com".into(),
                name: "Ana Ruiz".into()
            })
        );
        // A name isn't always there.
        assert!(person(&token(r#"{"email":"ana@example.com"}"#)).is_some());
        assert!(person(&token(r#"{"sub":"1"}"#)).is_none());
        assert!(person("nonsense").is_none());
    }
}
