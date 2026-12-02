//! The composer's GIF picker, on the user's own GIPHY API key. The key is
//! kept in the OS credential store and used only here: the UI learns whether
//! one is saved, gets GIPHY's answers, and gets a chosen GIF as a data URL
//! to put in the body. Which rendition to show or send is the UI's choice
//! (`lib/gifs.ts`).

use std::sync::Arc;
use std::time::Duration;

use keyring_core::{CredentialStore, Entry, Error};
use spark_mail::attachment::InlineImage;
use tauri::State;

use crate::ai::keys::{describe, platform_store};

const SERVICE: &str = "spark-rs";
const KEY_USER: &str = "giphy-key";
const API: &str = "https://api.giphy.com/v1/gifs";
/// A page of results in the picker.
const PAGE: u32 = 24;
/// GIPHY's content rating: what you'd send in a work email.
const RATING: &str = "pg";
/// Bigger than any rendition the picker sends (it picks one under 4 MB), so
/// this only stops a runaway download.
const MAX_GIF_BYTES: usize = 10 * 1024 * 1024;

pub struct Gifs {
    store: Result<Arc<CredentialStore>, String>,
    http: reqwest::Client,
}

impl Gifs {
    pub fn platform() -> Self {
        Self::with_store(platform_store())
    }

    fn with_store(store: Result<Arc<CredentialStore>, String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("spark-rs/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            // A GIF comes from GIPHY's own hosts, checked before the request;
            // a redirect could go anywhere.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("the TLS backend loads");
        Self { store, http }
    }

    fn entry(&self) -> Result<Entry, String> {
        let store = self.store.as_ref().map_err(Clone::clone)?;
        store
            .build(SERVICE, KEY_USER, None)
            .map_err(|e| describe(&e))
    }

    fn key(&self) -> Result<Option<String>, String> {
        match self.entry()?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(describe(&e)),
        }
    }

    /// Stores `key` (trimmed), or deletes the stored one when it's empty.
    fn set_key(&self, key: &str) -> Result<(), String> {
        let entry = self.entry()?;
        let key = key.trim();
        let result = if key.is_empty() {
            entry.delete_credential()
        } else {
            entry.set_password(key)
        };
        match result {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(describe(&e)),
        }
    }
}

/// Where in GIPHY to look: what's trending, or a search.
fn search_url(key: &str, query: &str, offset: u32) -> reqwest::Url {
    let query = query.trim();
    let (path, mut params) = if query.is_empty() {
        ("trending", vec![])
    } else {
        (
            "search",
            vec![("q", query.to_owned()), ("lang", "en".into())],
        )
    };
    params.extend([
        ("api_key", key.to_owned()),
        ("limit", PAGE.to_string()),
        ("offset", offset.to_string()),
        ("rating", RATING.into()),
    ]);
    reqwest::Url::parse_with_params(&format!("{API}/{path}"), &params).expect("a valid URL")
}

/// Only GIPHY's own https hosts (media0–4.giphy.com, i.giphy.com).
fn giphy_media(url: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(url).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    (url.scheme() == "https" && (host == "giphy.com" || host.ends_with(".giphy.com")))
        .then_some(url)
}

/// What to tell the user when GIPHY says no.
fn refusal(status: reqwest::StatusCode) -> String {
    match status.as_u16() {
        401 | 403 => "GIPHY didn't accept the API key. Check it in Settings > Composer.".into(),
        429 => {
            "That's as many GIF searches as GIPHY allows this key for now. Try again in a while."
                .into()
        }
        code => format!("GIPHY couldn't answer ({code}). Try again in a moment."),
    }
}

/// The request's own error, without its URL: that has the key in it.
fn failed(error: reqwest::Error) -> String {
    let error = error.without_url();
    if error.is_timeout() {
        "GIPHY took too long to answer.".into()
    } else if error.is_connect() {
        "Couldn't reach GIPHY. Check your internet connection.".into()
    } else {
        format!("Couldn't reach GIPHY: {error}")
    }
}

#[tauri::command]
pub fn has_gif_key(gifs: State<'_, Gifs>) -> Result<bool, String> {
    Ok(gifs.key()?.is_some())
}

/// Saves the GIPHY key, or with `""` removes it; says whether one is saved.
#[tauri::command]
pub fn save_gif_key(gifs: State<'_, Gifs>, key: String) -> Result<bool, String> {
    gifs.set_key(&key)?;
    Ok(gifs.key()?.is_some())
}

/// GIPHY's answer as it gave it: trending GIFs for an empty `query`.
#[tauri::command]
pub async fn search_gifs(
    gifs: State<'_, Gifs>,
    query: String,
    offset: u32,
) -> Result<serde_json::Value, String> {
    gifs.search(&query, offset).await
}

/// A GIF from GIPHY as a data URL for the body.
#[tauri::command]
pub async fn download_gif(gifs: State<'_, Gifs>, url: String) -> Result<String, String> {
    gifs.download(&url).await
}

impl Gifs {
    async fn search(&self, query: &str, offset: u32) -> Result<serde_json::Value, String> {
        let Some(key) = self.key()? else {
            return Err("Add your GIPHY API key to search for GIFs.".into());
        };
        let response = self
            .http
            .get(search_url(&key, query, offset))
            .send()
            .await
            .map_err(failed)?;
        if !response.status().is_success() {
            return Err(refusal(response.status()));
        }
        response.json().await.map_err(failed)
    }

    async fn download(&self, url: &str) -> Result<String, String> {
        let Some(url) = giphy_media(url) else {
            return Err("That GIF isn't from GIPHY.".into());
        };
        let response = self.http.get(url).send().await.map_err(failed)?;
        if !response.status().is_success() {
            return Err(refusal(response.status()));
        }
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            });
        if mime.as_deref().is_some_and(|m| m != "image/gif") {
            return Err("GIPHY sent something that isn't a GIF.".into());
        }
        if response
            .content_length()
            .is_some_and(|n| n as usize > MAX_GIF_BYTES)
        {
            return Err("That GIF is too big to send.".into());
        }
        let bytes = response.bytes().await.map_err(failed)?;
        if bytes.len() > MAX_GIF_BYTES {
            return Err("That GIF is too big to send.".into());
        }
        if !bytes.starts_with(b"GIF8") {
            return Err("GIPHY sent something that isn't a GIF.".into());
        }
        Ok(InlineImage {
            cid: String::new(),
            mime: "image/gif".into(),
            bytes: bytes.to_vec(),
        }
        .data_url())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring_core::mock;

    fn gifs() -> Gifs {
        Gifs::with_store(Ok(mock::Store::new().unwrap()))
    }

    #[test]
    fn the_key_is_saved_trimmed_and_removed_with_nothing() {
        let gifs = gifs();
        assert_eq!(gifs.key(), Ok(None));
        gifs.set_key(" abc123\n").unwrap();
        assert_eq!(gifs.key().unwrap().as_deref(), Some("abc123"));
        assert_eq!(
            gifs.entry().unwrap().get_specifiers(),
            Some(("spark-rs".to_owned(), "giphy-key".to_owned()))
        );
        gifs.set_key("").unwrap();
        assert_eq!(gifs.key(), Ok(None));
        gifs.set_key("").unwrap();
    }

    #[test]
    fn an_empty_search_is_trending() {
        let url = search_url("k", "  ", 0);
        assert_eq!(url.path(), "/v1/gifs/trending");
        assert!(!url.query().unwrap().contains("q="));
        let url = search_url("k&x", "this is fine", 48);
        assert_eq!(url.path(), "/v1/gifs/search");
        let query = url.query().unwrap();
        assert!(query.contains("q=this+is+fine"), "{query}");
        assert!(query.contains("api_key=k%26x"), "{query}");
        assert!(
            query.contains("offset=48") && query.contains("limit=24"),
            "{query}"
        );
        assert!(query.contains("rating=pg"), "{query}");
    }

    #[test]
    fn gifs_come_only_from_giphy_over_https() {
        assert!(giphy_media("https://media2.giphy.com/media/abc/giphy.gif?cid=1").is_some());
        assert!(giphy_media("https://i.giphy.com/abc.gif").is_some());
        assert!(giphy_media("http://media2.giphy.com/media/abc/giphy.gif").is_none());
        assert!(giphy_media("https://giphy.com.evil.example/a.gif").is_none());
        assert!(giphy_media("https://evilgiphy.com/a.gif").is_none());
        assert!(giphy_media("file:///C:/secret.gif").is_none());
        assert!(giphy_media("not a url").is_none());
    }

    /// Asks the real GIPHY, so it runs only with a key:
    /// `SPARK_TEST_GIPHY_KEY=… cargo test -p spark-desktop gifs -- --ignored`.
    #[tokio::test]
    #[ignore = "needs a GIPHY API key and the internet"]
    async fn searches_giphy_and_downloads_a_gif() {
        let Ok(key) = std::env::var("SPARK_TEST_GIPHY_KEY") else {
            return;
        };
        let gifs = gifs();
        assert!(
            gifs.search("this is fine", 0)
                .await
                .unwrap_err()
                .contains("API key")
        );
        gifs.set_key(&key).unwrap();
        let answer = gifs.search("this is fine", 0).await.unwrap();
        let data = answer["data"].as_array().unwrap();
        assert!(!data.is_empty());
        let url = data[0]["images"]["downsized"]["url"].as_str().unwrap();
        let gif = gifs.download(url).await.unwrap();
        assert!(
            gif.starts_with("data:image/gif;base64,R0lGOD"),
            "{}",
            &gif[..40]
        );
        assert!(
            gifs.search("", 0).await.unwrap()["data"]
                .as_array()
                .is_some_and(|d| !d.is_empty())
        );

        gifs.set_key("not-a-key").unwrap();
        let refused = gifs.search("fine", 0).await.unwrap_err();
        assert!(
            refused.contains("API key") && !refused.contains("not-a-key"),
            "{refused}"
        );
    }

    #[test]
    fn refusals_say_what_to_do() {
        assert!(refusal(reqwest::StatusCode::FORBIDDEN).contains("API key"));
        assert!(refusal(reqwest::StatusCode::TOO_MANY_REQUESTS).contains("Try again"));
        assert!(refusal(reqwest::StatusCode::BAD_GATEWAY).contains("502"));
    }
}
