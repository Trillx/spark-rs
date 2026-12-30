//! Settings → Your server: the connection to the user's own spark-server,
//! which has their phone. What only spark-rs knows, such as a snooze or a
//! blocked sender, goes both ways (`spark_link`); mail still comes from the
//! mail servers, so everything here works without it.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use spark_link::{Link, News, Problem};
use spark_mail::Secrets;
use spark_store::now_ms;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Notify;

use crate::mailbox::Mailbox;
use crate::secrets::MailSecrets;

/// Where the address is kept, with what this computer signs in with.
const SECRET: &str = "server";

#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    address: url::Url,
    credential: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Is {
    /// There's no server.
    #[default]
    Off,
    Connecting,
    Connected,
    /// It can't be reached or has a problem, and is tried again.
    Failing,
    /// It doesn't let this computer in anymore.
    Removed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    address: Option<String>,
    is: Is,
    problem: Option<String>,
    /// When it last answered (Unix ms), if it did since the app started.
    last: Option<i64>,
}

impl ServerView {
    /// Takes `news` in. Returns whether the UI has something new to show.
    fn hear(&mut self, news: &News) -> bool {
        let (is, problem) = match news {
            News::Changed => return false,
            News::Connected => (Is::Connected, None),
            News::Problem(problem @ Problem::Removed) => (Is::Removed, Some(problem.to_string())),
            News::Problem(problem) => (Is::Failing, Some(problem.to_string())),
        };
        if is == Is::Connected {
            self.last = Some(now_ms());
        }
        let new = self.is != is || self.problem != problem;
        (self.is, self.problem) = (is, problem);
        new
    }
}

pub struct Server {
    secrets: MailSecrets,
    view: Arc<Mutex<ServerView>>,
    /// Has a server that can't be reached tried now.
    retry: Arc<Notify>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Server {
    pub fn platform() -> Self {
        Self {
            secrets: MailSecrets::platform(),
            view: Arc::default(),
            retry: Arc::default(),
            task: Mutex::new(None),
        }
    }

    fn saved(&self) -> Result<Option<Saved>, String> {
        let saved = self.secrets.get(SECRET)?;
        Ok(saved.and_then(|json| serde_json::from_str(&json).ok()))
    }

    /// The server this computer is paired with, if any.
    pub fn link(&self) -> Result<Option<Link>, String> {
        let saved = self.saved()?;
        Ok(saved.map(|saved| Link::new(saved.address, saved.credential)))
    }

    /// Whether it last answered: asking a server that doesn't takes a while.
    pub fn answers(&self) -> bool {
        matches!(self.view().is, Is::Connecting | Is::Connected)
    }

    fn view(&self) -> ServerView {
        self.view.lock().unwrap().clone()
    }

    /// The window came to the front, maybe because the computer did.
    pub fn focused(&self) {
        if self.view().is == Is::Failing {
            self.retry.notify_one();
        }
    }

    /// Keeps this computer's mailbox and the server's in step from now on.
    fn keep(&self, app: &AppHandle, saved: Saved) {
        *self.view.lock().unwrap() = ServerView {
            address: Some(shown(&saved.address)),
            is: Is::Connecting,
            ..Default::default()
        };
        let (app, view, retry) = (app.clone(), self.view.clone(), self.retry.clone());
        let store = app.state::<Mailbox>().live.store();
        let task = tauri::async_runtime::spawn(async move {
            let link = Link::new(saved.address, saved.credential);
            let tell = |news: News| {
                let changed = view.lock().unwrap().hear(&news);
                if changed {
                    let _ = app.emit("server-changed", ());
                }
                if news == News::Changed {
                    let _ = app.emit("mailbox-changed", ());
                    let _ = app.emit("shared-changed", ());
                    // Mail someone was accepted for is sorted now.
                    crate::rules::wake(&app);
                }
            };
            link.keep_shared(&store, &retry, tell).await;
        });
        if let Some(before) = self.task.lock().unwrap().replace(task) {
            before.abort();
        }
    }

    fn stop(&self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
        *self.view.lock().unwrap() = ServerView::default();
    }
}

/// An address as the user knows it.
fn shown(address: &url::Url) -> String {
    let whole = address.as_str().trim_end_matches('/');
    whole.strip_prefix("https://").unwrap_or(whole).to_owned()
}

/// What the server's device list calls this computer.
fn computer_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Computer".into())
}

/// Connects to the server this computer was paired with, if any.
pub fn start(app: &AppHandle) {
    let server = app.state::<Server>();
    match server.saved() {
        Ok(Some(saved)) => server.keep(app, saved),
        Ok(None) => {}
        Err(e) => eprintln!("spark-rs: the server's sign-in can't be read: {e}"),
    }
}

#[tauri::command]
pub fn get_server(server: State<'_, Server>) -> ServerView {
    server.view()
}

/// The servers on the user's own computers, by address.
#[tauri::command]
pub async fn find_servers() -> Vec<String> {
    spark_link::find().await.iter().map(shown).collect()
}

/// Pairs with the server at `address`, for a code from there or a phone.
#[tauri::command]
pub async fn connect_server(
    app: AppHandle,
    server: State<'_, Server>,
    address: String,
    code: String,
) -> Result<ServerView, String> {
    let address = spark_link::address(&address)?;
    let credential = spark_link::pair(&address, &code, &computer_name())
        .await
        .map_err(|e| e.to_string())?;
    let saved = Saved {
        address,
        credential,
    };
    let json = serde_json::to_string(&saved).map_err(|e| e.to_string())?;
    if let Err(e) = server.secrets.set(SECRET, &json) {
        // Nobody could sign in with it: the server needn't list it.
        let _ = Link::new(saved.address, saved.credential).leave().await;
        return Err(e);
    }
    server.keep(&app, saved);
    Ok(server.view())
}

/// Goes on without the server. What came from it stays.
#[tauri::command]
pub async fn disconnect_server(
    mailbox: State<'_, Mailbox>,
    server: State<'_, Server>,
) -> Result<ServerView, String> {
    let saved = server.saved()?;
    server.secrets.set(SECRET, "")?;
    server.stop();
    let stopped = mailbox.live.engine.store().stop_sharing();
    if let Some(Saved {
        address,
        credential,
    }) = saved
    {
        // It may be off: then it lists this computer until the user removes it.
        tauri::async_runtime::spawn(async move {
            let _ = Link::new(address, credential).leave().await;
        });
    }
    stopped.map_err(|e| e.to_string())?;
    Ok(server.view())
}

/// Tries a server that couldn't be reached again now.
#[tauri::command]
pub fn retry_server(server: State<'_, Server>) {
    server.retry.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_hears_only_what_it_shows() {
        let mut view = ServerView::default();
        assert!(view.hear(&News::Connected));
        assert!(!view.hear(&News::Connected), "it answers all the time");
        assert!(!view.hear(&News::Changed));
        let since = view.last;
        assert!(since.is_some());
        assert!(view.hear(&News::Problem(Problem::Unreachable)));
        assert!(!view.hear(&News::Problem(Problem::Unreachable)));
        assert_eq!((view.is, view.last), (Is::Failing, since));
        assert!(view.hear(&News::Connected));
        assert_eq!((view.is, view.problem.clone()), (Is::Connected, None));
        assert!(view.hear(&News::Problem(Problem::Removed)));
        assert_eq!(view.is, Is::Removed);
    }

    #[test]
    fn an_address_shows_without_what_every_one_has() {
        let shown = |typed| shown(&spark_link::address(typed).unwrap());
        assert_eq!(shown("server.ts.net:8446"), "server.ts.net:8446");
        assert_eq!(shown("http://localhost:8377"), "http://localhost:8377");
    }
}
