//! The web app and what it asks of the server. It listens on this computer
//! only; `tailscale serve` puts it on the user's own devices over HTTPS,
//! which browsers want for notifications.

use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use spark_store::now_ms;
use url::Url;

use crate::devices::Device;
use crate::push::{Note, Subscription};
use crate::sync::{Server, Settings};

/// An error, in words for the user.
struct Failed(StatusCode, String);

impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<anyhow::Error> for Failed {
    fn from(e: anyhow::Error) -> Self {
        eprintln!("spark-server: {e:#}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

type Answer<T = Json<Value>> = Result<T, Failed>;

pub fn app(server: Arc<Server>) -> Router {
    let paired = Router::new()
        .route("/api/state", get(state))
        .route("/api/push", put(push_on).delete(push_off))
        .route("/api/test", post(test))
        .route("/api/settings", put(settings))
        .route("/api/devices/{id}", delete(forget))
        .layer(middleware::from_fn_with_state(server.clone(), only_paired));
    let mut app = Router::new().route("/api/pair", post(pair)).merge(paired);
    for (path, kind, bytes) in FILES {
        app = app.route(
            path,
            get(move || async move { ([(header::CONTENT_TYPE, *kind)], *bytes) }),
        );
    }
    app.layer(middleware::from_fn(guard)).with_state(server)
}

const FILES: &[(&str, &str, &[u8])] = &[
    (
        "/",
        "text/html; charset=utf-8",
        include_bytes!("../web/index.html"),
    ),
    (
        "/app.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/app.js"),
    ),
    (
        "/app.css",
        "text/css; charset=utf-8",
        include_bytes!("../web/app.css"),
    ),
    (
        "/sw.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/sw.js"),
    ),
    (
        "/app.webmanifest",
        "application/manifest+json",
        include_bytes!("../web/app.webmanifest"),
    ),
    ("/icon.png", "image/png", include_bytes!("../web/icon.png")),
];

/// Turns away changes another website asks for, such as trying pairing
/// codes, and says what a page of ours may do.
async fn guard(request: Request, next: Next) -> Response {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    if !reads && !own_page(request.headers()) {
        return Failed(StatusCode::FORBIDDEN, "Not from this page.".into()).into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// Browsers say which site a change comes from.
fn own_page(headers: &HeaderMap) -> bool {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    let (Some(origin), Some(host)) = (text(header::ORIGIN), text(header::HOST)) else {
        return false;
    };
    origin
        .split_once("://")
        .is_some_and(|(_, from)| from.eq_ignore_ascii_case(host))
}

/// What a paired device sends with each request. Not a cookie: browsers send
/// those to every port of a computer, so whatever else it serves would get it.
fn credential(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?;
    value.to_str().ok()?.strip_prefix("Bearer ")
}

async fn only_paired(
    State(server): State<Arc<Server>>,
    mut request: Request,
    next: Next,
) -> Answer<Response> {
    let device = match credential(request.headers()) {
        Some(credential) => server.devices.signed_in(credential)?,
        None => None,
    };
    let Some(device) = device else {
        return Err(Failed(
            StatusCode::UNAUTHORIZED,
            "This device isn't paired.".into(),
        ));
    };
    request.extensions_mut().insert(device);
    Ok(next.run(request).await)
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    name: String,
}

async fn pair(State(server): State<Arc<Server>>, Json(asked): Json<Pair>) -> Answer {
    let credential = server
        .devices
        .pair(&asked.code, &asked.name, now_ms())
        .map_err(|e| Failed(StatusCode::FORBIDDEN, e.to_string()))?;
    Ok(Json(json!({"credential": credential})))
}

async fn state(State(server): State<Arc<Server>>, Extension(device): Extension<Device>) -> Answer {
    let accounts = server
        .engine
        .store()
        .accounts()
        .map_err(anyhow::Error::from)?;
    let accounts: Vec<Value> = accounts
        .iter()
        .map(|a| json!({"label": a.label, "email": a.email, "status": server.status(a.id)}))
        .collect();
    let devices: Vec<Value> = server
        .devices
        .list()?
        .iter()
        .map(|d| {
            json!({
                "id": d.id, "name": d.name, "added": d.added,
                "push": d.push.is_some(), "current": d.id == device.id,
            })
        })
        .collect();
    Ok(Json(json!({
        "pushKey": server.pusher.public_key(),
        "pushEndpoint": device.push.map(|p| p.endpoint),
        "settings": server.settings()?,
        "accounts": accounts,
        "devices": devices,
        "recent": server.recent()?,
    })))
}

async fn push_on(
    State(server): State<Arc<Server>>,
    Extension(device): Extension<Device>,
    Json(subscription): Json<Subscription>,
) -> Answer {
    subscription
        .check()
        .map_err(|e| Failed(StatusCode::BAD_REQUEST, e.to_string()))?;
    server.devices.set_push(device.id, Some(subscription))?;
    Ok(Json(json!({})))
}

async fn push_off(
    State(server): State<Arc<Server>>,
    Extension(device): Extension<Device>,
) -> Answer {
    server.devices.set_push(device.id, None)?;
    Ok(Json(json!({})))
}

async fn test(State(server): State<Arc<Server>>, Extension(device): Extension<Device>) -> Answer {
    let note = Note {
        title: "spark-rs".into(),
        body: "New mail will look like this.".into(),
        tag: "test".into(),
    };
    let sent = server
        .notify_one(device.id, &note)
        .await
        .map_err(|e| Failed(StatusCode::BAD_GATEWAY, format!("Couldn't send it: {e:#}.")))?;
    Ok(Json(json!({"sent": sent})))
}

async fn settings(State(server): State<Arc<Server>>, Json(new): Json<Settings>) -> Answer {
    server.set_settings(new)?;
    Ok(Json(json!({})))
}

async fn forget(State(server): State<Arc<Server>>, Path(id): Path<u32>) -> Answer {
    if !server.devices.remove(id)? {
        return Err(Failed(
            StatusCode::NOT_FOUND,
            "That device is already gone.".into(),
        ));
    }
    Ok(Json(json!({})))
}

/// The address someone pasted from the browser after Microsoft's sign-in,
/// if it's the one the sign-in at `port` waits for.
pub fn pasted_redirect(pasted: &str, port: u16) -> Option<Url> {
    let url = Url::parse(pasted.trim()).ok()?;
    let ours = url.scheme() == "http"
        && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
        && url.port() == Some(port);
    ours.then_some(url)
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use reqwest::{Client, Method, StatusCode};

    use super::*;
    use crate::files::{Secrets, TestDir};
    use crate::push::tests::subscription;

    /// A server on a free port, without its sync.
    async fn start(dir: &TestDir) -> (Arc<Server>, SocketAddr) {
        let secrets = Arc::new(Secrets::open(&dir.0, &dir.0).unwrap());
        let server = Arc::new(Server::open(&dir.0, secrets).unwrap());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let app = app(server.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (server, at)
    }

    async fn ask(
        at: SocketAddr,
        method: Method,
        path: &str,
        credential: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Client::new()
            .request(method, format!("http://{at}{path}"))
            .header("Origin", format!("https://{at}"))
            .header("Authorization", format!("Bearer {credential}"));
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_string());
        }
        let answer = request.send().await.unwrap();
        let status = answer.status();
        let text = answer.text().await.unwrap();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn only_paired_devices_get_in() {
        let dir = TestDir::new("web");
        let (server, at) = start(&dir).await;
        // The page itself opens, to pair with.
        let page = reqwest::get(format!("http://{at}/")).await.unwrap();
        assert_eq!(page.status(), StatusCode::OK);
        assert!(page.headers().contains_key("content-security-policy"));

        let push = json!(subscription("https://web.push.apple.com/a"));
        for (method, path, body) in [
            (Method::GET, "/api/state", None),
            (Method::PUT, "/api/push", Some(push.clone())),
            (Method::DELETE, "/api/push", None),
            (Method::POST, "/api/test", None),
            (Method::PUT, "/api/settings", Some(json!({"notify": "off"}))),
            (Method::DELETE, "/api/devices/1", None),
        ] {
            let (status, _) = ask(at, method, path, "1.x", body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        }

        let wrong = json!({"code": "WRONG", "name": "Phone"});
        let (status, body) = ask(at, Method::POST, "/api/pair", "", Some(wrong)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body["error"].as_str().unwrap().contains("wrong"));

        let code = server.devices.new_code(now_ms()).unwrap();
        let right = json!({"code": code, "name": "Phone"});
        let (status, paired) = ask(at, Method::POST, "/api/pair", "", Some(right)).await;
        assert_eq!(status, StatusCode::OK);
        let credential = paired["credential"].as_str().unwrap();

        let (status, state) = ask(at, Method::GET, "/api/state", credential, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(state["devices"][0]["name"], "Phone");
        assert_eq!(state["settings"]["notify"], "people");
        assert_eq!(state["pushEndpoint"], Value::Null);

        let elsewhere = json!(subscription("https://pve01/a"));
        let (status, _) = ask(at, Method::PUT, "/api/push", credential, Some(elsewhere)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = ask(at, Method::PUT, "/api/push", credential, Some(push)).await;
        assert_eq!(status, StatusCode::OK);
        assert!(server.devices.list().unwrap()[0].push.is_some());

        let all = json!({"notify": "all"});
        ask(at, Method::PUT, "/api/settings", credential, Some(all)).await;
        assert_eq!(
            server.settings().unwrap().notify,
            spark_alerts::NotifyFor::All
        );

        ask(at, Method::DELETE, "/api/devices/1", credential, None).await;
        let (status, _) = ask(at, Method::GET, "/api/state", credential, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "locked out");
    }

    #[tokio::test]
    async fn another_sites_page_cant_change_anything() {
        let dir = TestDir::new("origin");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        for origin in [Some("https://other.tail1234.ts.net"), Some("null"), None] {
            let mut request = Client::new()
                .post(format!("http://{at}/api/pair"))
                .header("Content-Type", "application/json")
                .body(json!({"code": code, "name": "x"}).to_string());
            if let Some(origin) = origin {
                request = request.header("Origin", origin);
            }
            let status = request.send().await.unwrap().status();
            assert_eq!(status, StatusCode::FORBIDDEN, "{origin:?}");
        }
        assert!(server.devices.list().unwrap().is_empty());
        // The code wasn't tried.
        server.devices.pair(&code, "x", now_ms()).unwrap();
    }

    #[test]
    fn only_the_sign_ins_own_address_is_passed_on() {
        let good = "http://localhost:4123/?code=abc&state=x\n";
        assert!(pasted_redirect(good, 4123).is_some());
        for bad in [
            "http://localhost:4124/?code=abc",
            "https://localhost:4123/?code=abc",
            "http://evil.example:4123/?code=abc",
            "abc",
        ] {
            assert!(pasted_redirect(bad, 4123).is_none(), "{bad}");
        }
    }
}
