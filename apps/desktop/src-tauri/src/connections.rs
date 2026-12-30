//! Settings → Connections: the other apps the user connected for the AI
//! Assistant. They're the server's, which holds the sign-ins and asks the
//! apps, so the user's phone and this computer have the same ones; here
//! they're shown, set, and passed to this computer's own assistant.

use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use spark_assistant::{AppAnswer, AppCall, ConnectedApp};
use spark_link::{Method, Problem};
use tauri::{AppHandle, Manager, State};

use crate::server::Server;

/// A question to the assistant waits no longer than this for the apps' tools.
const APPS_WAIT: Duration = Duration::from_secs(5);
const VIEW_WAIT: Duration = Duration::from_secs(20);
/// The server gives an app 90 seconds, and may have to renew a sign-in first.
const APP_WAIT: Duration = Duration::from_secs(150);

const NO_SERVER: &str = "Connect this computer to your server first, in Settings → Your server.";

/// The apps as the server last had them, for the assistant.
#[derive(Default)]
pub struct Connections(Mutex<Vec<ConnectedApp>>);

impl Connections {
    pub fn apps(&self) -> Vec<ConnectedApp> {
        self.0.lock().unwrap().clone()
    }
}

/// Reads again what the assistant can use. Of a server that doesn't answer
/// it keeps what it had, so the assistant can say what's wrong.
pub async fn refresh(app: &AppHandle) {
    let server = app.state::<Server>();
    let link = server.link();
    let apps = match &link {
        Ok(Some(link)) if server.answers() => {
            match link.ask(Method::GET, "api/apps", None, APPS_WAIT).await {
                Ok(apps) => apps,
                // It's from before there were any, or lets this computer in no more.
                Err(Problem::Old | Problem::Removed) => Vec::new(),
                Err(_) => return,
            }
        }
        Ok(None) => Vec::new(),
        _ => return,
    };
    *app.state::<Connections>().0.lock().unwrap() = apps;
}

/// Has the server run a tool of an app's for the assistant.
pub async fn run(app: &AppHandle, call: &AppCall) -> Result<AppAnswer, String> {
    let link = app.state::<Server>().link()?.ok_or(NO_SERVER)?;
    let body = json!(call);
    let ran = link.ask(Method::POST, "api/apps/run", Some(&body), APP_WAIT);
    ran.await.map_err(|problem| match problem {
        Problem::Said(why) => why,
        // It may have been on its way already.
        problem if call.approved => {
            format!("{problem} It may have gone through all the same: look before trying again.")
        }
        problem => problem.to_string(),
    })
}

/// What Settings → Connections asks of the server.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Asks {
    List,
    One { id: u32 },
    Add { url: String, key: String },
    SignIn { id: u32, key: String },
    Change { id: u32, change: Value },
    ReadTools { id: u32 },
    Remove { id: u32 },
}

impl Asks {
    fn request(self) -> (Method, String, Option<Value>, Duration) {
        let one = |id: u32| format!("api/connections/{id}");
        match self {
            Self::List => (Method::GET, "api/connections".into(), None, VIEW_WAIT),
            Self::One { id } => (Method::GET, one(id), None, VIEW_WAIT),
            Self::Add { url, key } => {
                let new = json!({"url": url, "key": key});
                (Method::POST, "api/connections".into(), Some(new), APP_WAIT)
            }
            Self::SignIn { id, key } => {
                let key = json!({"key": key});
                let path = one(id) + "/sign-in";
                (Method::POST, path, Some(key), APP_WAIT)
            }
            Self::Change { id, change } => (Method::PUT, one(id), Some(change), VIEW_WAIT),
            Self::ReadTools { id } => (Method::POST, one(id) + "/tools", None, APP_WAIT),
            Self::Remove { id } => (Method::DELETE, one(id), None, VIEW_WAIT),
        }
    }
}

#[tauri::command]
pub async fn connections(server: State<'_, Server>, asks: Asks) -> Result<Value, String> {
    let link = server.link()?.ok_or(NO_SERVER)?;
    let (method, path, body, wait) = asks.request();
    let answer = link.ask(method, &path, body.as_ref(), wait).await;
    answer.map_err(|problem| problem.to_string())
}

/// The names of the apps the assistant can use now.
#[tauri::command]
pub async fn connected_apps(app: AppHandle) -> Vec<String> {
    refresh(&app).await;
    let apps = app.state::<Connections>().apps();
    apps.into_iter().map(|app| app.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_asks_is_what_the_server_takes() {
        let request = |asks: Value| serde_json::from_value::<Asks>(asks).unwrap().request();
        let (method, path, body, _) = request(json!({"do": "list"}));
        assert_eq!(
            (method, path.as_str(), body),
            (Method::GET, "api/connections", None)
        );
        let (method, path, body, _) = request(json!({"do": "signIn", "id": 7, "key": "k"}));
        assert_eq!(
            (method, path.as_str()),
            (Method::POST, "api/connections/7/sign-in")
        );
        assert_eq!(body, Some(json!({"key": "k"})));
        let change = json!({"tool": {"name": "get-job", "rule": null}});
        let (method, path, body, _) = request(json!({"do": "change", "id": 7, "change": change}));
        assert_eq!((method, path.as_str()), (Method::PUT, "api/connections/7"));
        assert_eq!(body, Some(change));
        let (method, path, ..) = request(json!({"do": "readTools", "id": 7}));
        assert_eq!(
            (method, path.as_str()),
            (Method::POST, "api/connections/7/tools")
        );
    }
}
