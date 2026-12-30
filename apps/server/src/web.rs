//! The web app and what it asks of the server. It listens on this computer
//! only; `tailscale serve` puts it on the user's own devices over HTTPS,
//! which browsers want for notifications.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use spark_mail::{Error, trackers};
use spark_store::now_ms;
use url::Url;

use crate::devices::Device;
use crate::mail::{self, Card, Change};
use crate::push::{Note, Subscription};
use crate::sync::{Server, Settings};

/// An error, in words for the user.
struct Failed(StatusCode, String);

impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

impl From<spark_store::Error> for Failed {
    fn from(e: spark_store::Error) -> Self {
        anyhow::Error::from(e).into()
    }
}

/// What a mail server answered, when an email had to be fetched from it.
impl From<Error> for Failed {
    fn from(e: Error) -> Self {
        match e {
            Error::Gone => Self(
                StatusCode::NOT_FOUND,
                "It's no longer on the mail server.".into(),
            ),
            Error::Network { .. } => Self(
                StatusCode::BAD_GATEWAY,
                format!("It hasn't been downloaded yet. {e}."),
            ),
            e => Self(StatusCode::BAD_GATEWAY, e.to_string()),
        }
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
        .route("/api/inbox", get(inbox).post(put_back))
        .route("/api/mail/{id}", get(conversation).post(change))
        .route("/api/mail/{id}/body", get(body))
        .route("/api/mail/{id}/images", get(images))
        .route("/api/mail/{id}/files/{index}", get(file))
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
        "/common.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/common.js"),
    ),
    (
        "/body.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/body.js"),
    ),
    (
        "/mail.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/mail.js"),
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

/// What a page of ours may do. Emails show in frames of the page, which its
/// policy holds for too: they bring styles and pictures of their own. The
/// frames' own policy (web/body.js) allows them nothing else.
const POLICY: &str = "default-src 'self'; img-src 'self' data: https:; \
     style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
     frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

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
        (header::CONTENT_SECURITY_POLICY, POLICY),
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

/// Rows to a card, before the user asks for more.
const ROWS: usize = 5;
const SEEN_ROWS: usize = 30;

/// `rows` has how many the user wants of the cards they asked for more of.
async fn inbox(
    State(server): State<Arc<Server>>,
    Query(rows): Query<HashMap<Card, usize>>,
) -> Answer {
    let cards = mail::inbox(&server.engine.store(), |card| {
        let few = if card == Card::Seen { SEEN_ROWS } else { ROWS };
        rows.get(&card).copied().unwrap_or(few)
    })?;
    let accounts = server.engine.store().accounts()?;
    let accounts: Vec<Value> = accounts
        .iter()
        .map(|a| json!({"id": a.id, "label": a.label, "color": a.color}))
        .collect();
    Ok(Json(json!({"accounts": accounts, "cards": cards})))
}

fn no_email() -> Failed {
    Failed(
        StatusCode::NOT_FOUND,
        "That email isn't here anymore.".into(),
    )
}

async fn conversation(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    let conversation = mail::conversation(&server.engine.store(), id)?.ok_or_else(no_email)?;
    Ok(Json(json!(conversation)))
}

async fn change(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(what): Json<Change>,
) -> Answer {
    let changed = mail::change(&mut server.engine.store(), id, what, now_ms())?;
    let (account, ids) = changed.ok_or_else(no_email)?;
    server.push_soon(account);
    Ok(Json(json!({"ids": ids})))
}

async fn put_back(State(server): State<Arc<Server>>, Json(ids): Json<Vec<i64>>) -> Answer {
    let accounts = mail::put_back(&mut server.engine.store(), &ids, now_ms())?;
    for account in accounts {
        server.push_soon(account);
    }
    Ok(Json(json!({})))
}

async fn body(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    // Older mail is stored without its body until it's opened.
    server.engine.fetch_body(id).await?;
    let content = server.engine.store().content(id)?.ok_or_else(no_email)?;
    let files: Vec<Value> = content
        .attachments
        .iter()
        .map(|a| json!({"name": a.name, "mime": a.mime, "size": a.size}))
        .collect();
    Ok(Json(json!({
        "text": content.text,
        "html": content.html.as_deref().map(trackers::strip),
        "to": content.to,
        "cc": content.cc,
        "files": files,
    })))
}

/// The pictures an email has inside it, by the ids its HTML names them with.
async fn images(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    let images = server.engine.inline_images(id).await?;
    let images = images.iter().map(|i| (i.cid.clone(), json!(i.data_url())));
    Ok(Json(Value::Object(images.collect())))
}

/// An attachment. It never opens as a page of ours, whatever it is.
async fn file(
    State(server): State<Arc<Server>>,
    Path((id, index)): Path<(i64, usize)>,
) -> Answer<impl IntoResponse> {
    let file = server.engine.attachment(id, index).await?;
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_DISPOSITION, "attachment"),
    ];
    Ok((headers, file.bytes))
}

/// The address someone pasted from the browser after signing in,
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
            (Method::GET, "/api/inbox", None),
            (Method::POST, "/api/inbox", Some(json!([1]))),
            (Method::GET, "/api/mail/1", None),
            (Method::POST, "/api/mail/1", Some(json!("done"))),
            (Method::GET, "/api/mail/1/body", None),
            (Method::GET, "/api/mail/1/images", None),
            (Method::GET, "/api/mail/1/files/0", None),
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
    async fn a_phone_reads_mail_and_marks_it_done() {
        let dir = TestDir::new("mail");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let account = server
            .engine
            .store()
            .add_account(&spark_store::NewAccount {
                kind: spark_store::AccountKind::Imap,
                email: "me@example.com",
                name: "Me",
                label: "Work",
                config: "{}",
            })
            .unwrap();
        for uid in 1..=7 {
            let incoming = spark_store::Incoming {
                account_id: account.id,
                mailbox: Some("INBOX".into()),
                uid: Some(uid),
                message_id: Some(format!("<{uid}@x>")),
                from_address: "ana@example.com".into(),
                subject: format!("Lunch {uid}"),
                text: "At noon?".into(),
                date: uid.into(),
                unread: true,
                ..Default::default()
            };
            server
                .engine
                .store()
                .add_incoming(&incoming, false)
                .unwrap();
        }
        let get = |path: &'static str| ask(at, Method::GET, path, &credential, None);

        let (_, inbox) = get("/api/inbox").await;
        assert_eq!(inbox["accounts"][0]["label"], "Work");
        let card = &inbox["cards"][0];
        assert_eq!(
            (&card["card"], &card["total"]),
            (&json!("people"), &json!(7))
        );
        assert_eq!(card["rows"].as_array().unwrap().len(), ROWS);
        let (_, more) = get("/api/inbox?people=6&seen=40").await;
        assert_eq!(more["cards"][0]["rows"].as_array().unwrap().len(), 6);

        let id = card["rows"][0]["id"].as_i64().unwrap();
        let mail = format!("/api/mail/{id}");
        let (_, opened) = ask(at, Method::GET, &mail, &credential, None).await;
        assert_eq!(opened["subject"], "Lunch 7");
        let body = format!("{mail}/body");
        let (_, body) = ask(at, Method::GET, &body, &credential, None).await;
        assert_eq!(body["text"], "At noon?");

        let done = Some(json!("done"));
        let (status, changed) = ask(at, Method::POST, &mail, &credential, done).await;
        assert_eq!((status, &changed["ids"]), (StatusCode::OK, &json!([id])));
        assert_eq!(get("/api/inbox").await.1["cards"][0]["total"], 6);
        let ids = Some(changed["ids"].clone());
        ask(at, Method::POST, "/api/inbox", &credential, ids).await;
        assert_eq!(get("/api/inbox").await.1["cards"][0]["total"], 7);

        let (status, gone) = get("/api/mail/999").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(gone["error"].is_string());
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
