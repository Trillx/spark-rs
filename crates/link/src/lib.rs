//! The desktop app's connection to the user's own spark-server: it pairs with
//! the server once, as a phone does, and from then on keeps what only spark-rs
//! knows the same in both mailboxes (`spark_store::shared`).
//!
//! It asks, and the server answers: with nothing to tell, the app's request
//! waits there until something changes, so it hears of that at once. Without
//! the server the app goes on by itself, and both catch up later.

use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub use reqwest::Method;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use spark_store::{Answer, Ask, Store, now_ms};
use tokio::sync::Notify;
use tokio::time::sleep;
use url::Url;

mod find;

pub use find::find;

const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// The server holds a request that waits for 45 seconds.
const ANSWER_WAIT: Duration = Duration::from_secs(75);
const PAIR_WAIT: Duration = Duration::from_secs(20);
/// How soon a change here goes to the server.
const LOOK_EVERY: Duration = Duration::from_millis(500);
/// How long after a failure the next try is, doubling up to the longest.
const RETRY_AFTER: Duration = Duration::from_secs(2);
const RETRY_LONGEST: Duration = Duration::from_secs(60);
/// So many messages in a row bring any two mailboxes together. Should there
/// be more, something is wrong, and they get slower.
const MANY: u32 = 50;

/// Why the two aren't in step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It doesn't answer: one of the two is offline, or Tailscale is off.
    Unreachable,
    /// The user removed this computer on another device.
    Removed,
    /// Its spark-rs is from before computers could connect.
    Old,
    /// Something else answers there.
    NotOurs,
    /// What the server says is wrong.
    Said(String),
    /// This computer's mailbox can't be read or written.
    Here(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Unreachable => {
                "Couldn't reach your server. Check that it's on, and that Tailscale is \
                 connected on both computers."
            }
            Self::Removed => {
                "This computer was removed from your server's devices. Connect it again with a \
                 new code."
            }
            Self::Old => "Your server runs an older spark-rs. Update it, and this connects.",
            Self::NotOurs => "That address isn't a spark-rs server.",
            Self::Said(what) | Self::Here(what) => what,
        })
    }
}

impl std::error::Error for Problem {}

impl From<spark_store::Error> for Problem {
    fn from(e: spark_store::Error) -> Self {
        Self::Here(format!("Couldn't use the mail database: {e}"))
    }
}

type Result<T, E = Problem> = std::result::Result<T, E>;

/// What `keep_shared` has to tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The server answered.
    Connected,
    /// Something in this mailbox changed, as it had in the server's.
    Changed,
    /// It doesn't work, for now: it's tried again.
    Problem(Problem),
}

/// The server's address, from what the user typed or pasted.
pub fn address(typed: &str) -> std::result::Result<Url, String> {
    let typed = typed.trim();
    let whole = match typed.contains("://") {
        true => typed.to_owned(),
        false => format!("https://{typed}"),
    };
    let url = Url::parse(&whole).ok().filter(|_| !typed.is_empty());
    let url = url.filter(|url| url.host_str().is_some_and(|host| !host.is_empty()));
    let Some(url) = url else {
        return Err("Enter your server's address, like server.tail1234.ts.net.".into());
    };
    let here = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && here) {
        return Err("Your server's address starts with https://.".into());
    }
    let origin = url.origin().ascii_serialization();
    Url::parse(&origin).map_err(|e| e.to_string())
}

fn client() -> Client {
    Client::builder()
        .user_agent("spark-rs")
        .connect_timeout(CONNECT_WAIT)
        // It would take what this signs in with somewhere else.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the TLS backend loads")
}

/// Sends a request to the server at `address`, which takes changes only from
/// a page of its own, and reads the answer.
async fn ask<T: for<'de> Deserialize<'de>>(address: &Url, request: RequestBuilder) -> Result<T> {
    let request = request.header("Origin", address.origin().ascii_serialization());
    let answer = request.send().await.map_err(|_| Problem::Unreachable)?;
    let status = answer.status();
    let body = answer.bytes().await.map_err(|_| Problem::Unreachable)?;
    if status.is_success() {
        return serde_json::from_slice(&body).map_err(|_| Problem::NotOurs);
    }
    #[derive(Deserialize)]
    struct Failed {
        error: String,
    }
    let said = serde_json::from_slice::<Failed>(&body).ok();
    Err(match (status, said) {
        (StatusCode::UNAUTHORIZED, Some(_)) => Problem::Removed,
        (_, Some(said)) => Problem::Said(said.error),
        (StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED, None) => Problem::Old,
        // `tailscale serve` answers for a server that isn't running.
        (StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE, None) => Problem::Unreachable,
        (_, None) => Problem::NotOurs,
    })
}

/// Pairs this computer, called `name` there, with the server, for a code from
/// it. Returns what it signs in with from then on.
pub async fn pair(address: &Url, code: &str, name: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Paired {
        credential: String,
    }
    let request = client()
        .post(url(address, "api/pair"))
        .json(&json!({"code": code, "name": name}))
        .timeout(PAIR_WAIT);
    match ask::<Paired>(address, request).await {
        Ok(paired) => Ok(paired.credential),
        // Every spark-server can do this.
        Err(Problem::Old) => Err(Problem::NotOurs),
        Err(e) => Err(e),
    }
}

fn url(address: &Url, path: &str) -> Url {
    address.join(path).expect("a path of ours")
}

/// A server this computer is paired with.
pub struct Link {
    address: Url,
    credential: String,
    http: Client,
}

impl Link {
    pub fn new(address: Url, credential: String) -> Self {
        Self {
            address,
            credential,
            http: client(),
        }
    }

    async fn exchange(&self, about: &Ask, wait: bool) -> Result<Answer> {
        #[derive(Serialize)]
        struct Asking<'a> {
            #[serde(flatten)]
            ask: &'a Ask,
            wait: bool,
        }
        let request = self
            .http
            .post(url(&self.address, "api/shared"))
            .bearer_auth(&self.credential)
            .json(&Asking { ask: about, wait })
            .timeout(ANSWER_WAIT);
        ask(&self.address, request).await
    }

    /// Asks the server's `path` something, with a `body` if it takes one, and
    /// waits up to `wait` for the answer.
    pub async fn ask<T: for<'de> Deserialize<'de>>(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
    ) -> Result<T> {
        let mut request = self.http.request(method, url(&self.address, path));
        if let Some(body) = body {
            request = request.json(body);
        }
        let request = request.bearer_auth(&self.credential).timeout(wait);
        ask(&self.address, request).await
    }

    /// Takes this computer off the server's devices.
    pub async fn leave(&self) -> Result<()> {
        let id = self.credential.split('.').next().unwrap_or_default();
        let request = self
            .http
            .delete(url(&self.address, &format!("api/devices/{id}")))
            .bearer_auth(&self.credential)
            .timeout(PAIR_WAIT);
        match ask::<serde_json::Value>(&self.address, request).await {
            Ok(_) | Err(Problem::Removed) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Keeps `store` and the server's mailbox the same, as far as this goes,
    /// and `tell`s of it. After a failure it tries again in a while, or when
    /// `retry` says so. It ends when the server doesn't let this computer in
    /// anymore.
    pub async fn keep_shared(
        &self,
        store: &Mutex<Store>,
        retry: &Notify,
        tell: impl Fn(News) + Send + Sync,
    ) {
        let mut here = Here {
            store,
            tell,
            noted: None,
            look_after: LOOK_EVERY,
        };
        let mut wait = RETRY_AFTER;
        loop {
            let mut connected = false;
            let problem = match self.share(&mut here, &mut connected).await {
                Ok(never) => match never {},
                Err(problem) => problem,
            };
            let removed = problem == Problem::Removed;
            (here.tell)(News::Problem(problem));
            if removed {
                return;
            }
            if connected {
                wait = RETRY_AFTER;
            }
            // When the user changed something decides if it holds, so that's
            // noted all the same.
            let over = sleep(wait);
            tokio::pin!(over);
            loop {
                tokio::select! {
                    () = &mut over => break,
                    () = retry.notified() => break,
                    _ = here.changed() => {}
                }
            }
            wait = (wait * 2).min(RETRY_LONGEST);
        }
    }

    /// Tells the server what changed here and hears what did there, until
    /// that fails.
    async fn share<F: Fn(News)>(
        &self,
        here: &mut Here<'_, F>,
        connected: &mut bool,
    ) -> Result<std::convert::Infallible> {
        here.note()?;
        let mut in_step = false;
        let mut in_a_row = 0;
        loop {
            let about = here.store().shared_ask()?;
            let answer = if in_step && about.is_empty() {
                in_a_row = 0;
                tokio::select! {
                    answer = self.exchange(&about, true) => answer?,
                    changed = here.changed() => {
                        changed?;
                        continue;
                    }
                }
            } else {
                in_a_row += 1;
                if in_a_row > MANY {
                    sleep(Duration::from_secs(1)).await;
                }
                self.exchange(&about, false).await?
            };
            *connected = true;
            (here.tell)(News::Connected);
            let changed = here.store().take_shared(&about, &answer, now_ms())?;
            if changed {
                (here.tell)(News::Changed);
            }
            in_step = !answer.more;
        }
    }
}

/// This computer's mailbox.
struct Here<'a, F> {
    store: &'a Mutex<Store>,
    tell: F,
    /// How it was when its changes were last noted (`Store::stamp`).
    noted: Option<(i64, u64)>,
    look_after: Duration,
}

impl<F: Fn(News)> Here<'_, F> {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Notes what the user changed since the last time.
    fn note(&mut self) -> Result<()> {
        let (changed, noted, took) = {
            let mut store = self.store();
            if self.noted == Some(store.stamp()?) {
                return Ok(());
            }
            let started = Instant::now();
            let changed = store.note_shared(now_ms())?;
            (changed, store.stamp()?, started.elapsed())
        };
        self.noted = Some(noted);
        // While mail downloads it changes all the time, and others need it.
        self.look_after = LOOK_EVERY.max(took * 20);
        if changed {
            (self.tell)(News::Changed);
        }
        Ok(())
    }

    /// Returns once there's something to tell the server.
    async fn changed(&mut self) -> Result<()> {
        loop {
            sleep(self.look_after).await;
            self.note()?;
            if self.store().has_unsent_shared()? {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_taken_as_people_write_it() {
        for typed in [
            "server.tail1234.ts.net:8446",
            " https://server.tail1234.ts.net:8446/#settings ",
            "https://Server.tail1234.ts.net:8446/api/state?a=b",
            "https://me:secret@server.tail1234.ts.net:8446",
        ] {
            let url = address(typed).unwrap();
            assert_eq!(url.as_str(), "https://server.tail1234.ts.net:8446/");
        }
        assert_eq!(
            address("server.tail1234.ts.net:443").unwrap().as_str(),
            "https://server.tail1234.ts.net/"
        );
        assert!(address("http://localhost:8377").is_ok());
        for typed in ["", "  ", "https://", "my server", "file:///etc/passwd"] {
            assert!(address(typed).is_err(), "{typed}");
        }
        let open = address("http://server.example.com").unwrap_err();
        assert!(open.contains("https://"), "{open}");
    }
}
