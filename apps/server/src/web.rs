//! The web app and what it asks of the server. It listens on this computer
//! only; `tailscale serve` puts it on the user's own devices over HTTPS,
//! which browsers want for notifications.

use std::collections::HashMap;
use std::convert::Infallible;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock};

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use spark_assistant::{AppAnswer, AppCall, ConnectedApp};
use spark_mail::draft::{Draft, MAX_ATTACHMENTS_BYTES};
use spark_mail::engine::{folder_has_older, inbox_has_older};
use spark_mail::invite::{self, Invite};
use spark_mail::{Error, QueuedChange, template, trackers};
use spark_store::{Decision, Folder, GatekeeperMode, NewTemplate, ReminderChange, now_ms};
use url::Url;

use crate::ai::{Asked, Refused, Setup};
use crate::alerts::PhoneClock;
use crate::brief;
use crate::calendar::{self, Span};
use crate::connections;
use crate::devices::Device;
use crate::mail::{self, Card, Change, List, Was};
use crate::push::{Note, Subscription};
use crate::quiet::Quiet;
use crate::reminders;
use crate::shared;
use crate::sync::{Server, Settings};
use crate::write::Start;
use crate::writing;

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
            Error::Config(why) => Self(StatusCode::BAD_REQUEST, why),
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
        .route("/api/clock", put(clock))
        .route("/api/quiet", put(quiet))
        .route("/api/pause", put(pause))
        .route("/api/devices/{id}", delete(forget))
        .route("/api/pairing", post(new_code))
        .route("/api/shared", post(share))
        .route("/api/inbox", get(inbox))
        .route("/api/brief", post(catch_up).delete(put_brief_away))
        .route("/api/brief/live", get(live_brief))
        .route("/api/list/{list}", get(list))
        .route("/api/folders", get(folders))
        .route("/api/search", get(search).post(search_servers))
        .route("/api/sync", post(sync))
        .route("/api/mail", post(change))
        .route("/api/undo", post(put_back))
        .route("/api/reminders", get(reminders).post(remind))
        .route("/api/reminders/undo", post(undo_remind))
        .route(
            "/api/reminders/{id}",
            put(move_reminder).delete(remove_reminder),
        )
        .route("/api/calendar", get(calendar).post(refresh_calendar))
        .route("/api/events", post(make_event))
        .route(
            "/api/events/{id}",
            get(event).put(change_event).delete(delete_event),
        )
        .route("/api/events/{id}/answer", post(answer_event))
        .route("/api/mail/{id}", get(conversation))
        .route("/api/mail/{id}/body", get(body))
        .route("/api/mail/{id}/images", get(images))
        .route("/api/mail/{id}/files/{index}", get(file))
        .route("/api/mail/{id}/unsubscribe", post(unsubscribe))
        .route("/api/mail/{id}/answer", post(answer_invite))
        .route("/api/gatekeeper", put(gatekeeper).post(decide_senders))
        .route("/api/write", post(write))
        .route("/api/senders", get(senders))
        .route("/api/people", get(people))
        .route("/api/files", post(upload))
        .route("/api/send", post(send))
        .route("/api/drafts", post(save_draft))
        .route("/api/drafts/{id}", delete(discard_draft))
        .route("/api/templates", get(templates).post(save_template))
        .route("/api/templates/{id}", delete(delete_template))
        .route("/api/templates/{id}/used", post(template_used))
        .route("/api/outbox", get(outbox))
        .route("/api/outbox/{id}", put(reschedule).delete(take_back))
        .route("/api/outbox/{id}/undo", post(undo_send))
        .route("/api/ai", get(ai).put(set_up_ai))
        .route("/api/ai/models", get(models))
        .route("/api/ai/write", post(write_with_ai))
        .route("/api/connections", get(connections).post(connect))
        .route(
            "/api/connections/{id}",
            get(connection).put(change_connection).delete(disconnect),
        )
        .route("/api/connections/{id}/sign-in", post(sign_in_to))
        .route("/api/connections/{id}/tools", post(read_tools))
        .route("/api/apps", get(apps))
        .route("/api/apps/run", post(run_app_tool))
        .route("/api/chats", get(chats).post(ask_assistant))
        .route("/api/chats/{id}", get(chat).delete(delete_chat))
        .route("/api/chats/{id}/live", get(live))
        .route("/api/chats/{id}/stop", post(stop))
        .route("/api/chats/{id}/away", post(away))
        .route("/api/chats/{id}/card", post(decide))
        // Signatures can have pictures in them, beside the files.
        .layer(DefaultBodyLimit::max(MAX_ATTACHMENTS_BYTES as usize * 2))
        .layer(middleware::from_fn_with_state(server.clone(), only_paired));
    let mut app = Router::new()
        .route("/api/pair", post(pair))
        .route(CONNECTED, get(connected))
        .merge(paired);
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
        "/dark.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/dark.js"),
    ),
    (
        "/gestures.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/gestures.js"),
    ),
    (
        "/sheet.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/sheet.js"),
    ),
    (
        "/later.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/later.js"),
    ),
    (
        "/actions.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/actions.js"),
    ),
    (
        "/list.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/list.js"),
    ),
    (
        "/brief.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/brief.js"),
    ),
    (
        "/reader.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/reader.js"),
    ),
    (
        "/addresses.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/addresses.js"),
    ),
    (
        "/compose.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/compose.js"),
    ),
    (
        "/polish.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/polish.js"),
    ),
    (
        "/outbox.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/outbox.js"),
    ),
    (
        "/reminders.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/reminders.js"),
    ),
    (
        "/quiet.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/quiet.js"),
    ),
    (
        "/calendar.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/calendar.js"),
    ),
    (
        "/event.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/event.js"),
    ),
    (
        "/dates.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/dates.js"),
    ),
    (
        "/plan.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/plan.js"),
    ),
    (
        "/people.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/people.js"),
    ),
    (
        "/markdown.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/markdown.js"),
    ),
    (
        "/answer.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/answer.js"),
    ),
    (
        "/words.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/words.js"),
    ),
    (
        "/assistant.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/assistant.js"),
    ),
    (
        "/provider.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/provider.js"),
    ),
    (
        "/connections.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/connections.js"),
    ),
    (
        "/invite.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/invite.js"),
    ),
    (
        "/senders.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/senders.js"),
    ),
    (
        "/templates.js",
        "text/javascript; charset=utf-8",
        include_bytes!("../web/templates.js"),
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

/// Names what `FILES` hold, for an open app to load itself again after an update.
static VERSION: LazyLock<String> = LazyLock::new(|| {
    let mut hasher = DefaultHasher::new();
    FILES.hash(&mut hasher);
    format!("{:x}", hasher.finish())
});

/// What a page of ours may do. Emails show in frames of the page, which its
/// policy holds for too: they bring styles and pictures of their own. The
/// frames' own policy (web/body.js) allows them nothing else.
const POLICY: &str = "default-src 'self'; img-src 'self' data: blob: https:; \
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
        return Err(not_paired());
    };
    request.extensions_mut().insert(device);
    Ok(next.run(request).await)
}

fn not_paired() -> Failed {
    Failed(StatusCode::UNAUTHORIZED, "This device isn't paired.".into())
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
                "computer": d.computer,
            })
        })
        .collect();
    Ok(Json(json!({
        "version": *VERSION,
        "pushKey": server.pusher.public_key(),
        "pushEndpoint": device.push.map(|p| p.endpoint),
        "settings": server.settings()?,
        "clock": server.event_alerts.clock()?,
        "quiet": server.quiet.state(now_ms(), server.event_alerts.zone()?)?,
        "ai": server.ai.ready(),
        "apps": server.connections.names(),
        "calendar": calendar::any(&server)?,
        "gatekeeper": server.engine.store().gatekeeper_mode()?,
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
        badge: None,
        until: None,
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

async fn clock(State(server): State<Arc<Server>>, Json(clock): Json<PhoneClock>) -> Answer {
    server.event_alerts.set_clock(clock)?;
    Ok(Json(json!({})))
}

async fn quiet(State(server): State<Arc<Server>>, Json(new): Json<Quiet>) -> Answer {
    if !server.quiet.set(new)? {
        return Err(Failed(
            StatusCode::BAD_REQUEST,
            "Those aren't times of the week.".into(),
        ));
    }
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Pause {
    /// Unix ms; without it, the pause is over.
    until: Option<i64>,
}

async fn pause(State(server): State<Arc<Server>>, Json(asked): Json<Pause>) -> Answer {
    server.quiet.pause(asked.until)?;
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

/// A pairing code for another device, from one that's let in: the user needn't
/// go to the server for it.
async fn new_code(State(server): State<Arc<Server>>) -> Answer {
    let code = server.devices.new_code(now_ms())?;
    Ok(Json(json!({"code": code})))
}

async fn share(
    State(server): State<Arc<Server>>,
    Extension(device): Extension<Device>,
    Json(asked): Json<shared::Asked>,
) -> Answer<Json<spark_store::Answer>> {
    if !device.computer {
        server.devices.is_computer(device.id)?;
    }
    let answer = server.share(device.id, &asked).await?;
    answer.map(Json).ok_or_else(not_paired)
}

/// Rows to a card, before the user asks for more.
const ROWS: usize = 5;
const SEEN_ROWS: usize = 30;

/// Rows of the other lists.
const LIST_ROWS: usize = 40;

/// The accounts, by what rows show of them.
fn accounts(server: &Server) -> Answer<Vec<Value>> {
    let accounts = server.engine.store().accounts()?;
    Ok(accounts
        .iter()
        .map(|a| json!({"id": a.id, "label": a.label, "color": a.color}))
        .collect())
}

/// One account's mail, or everyone's.
#[derive(Deserialize)]
struct Of {
    account: Option<i64>,
}

/// `rows` has how many the user wants of the cards they asked for more of.
async fn inbox(
    State(server): State<Arc<Server>>,
    Query(of): Query<Of>,
    Query(rows): Query<HashMap<String, String>>,
) -> Answer {
    let shown = |card| {
        let name = json!(card);
        let wanted = rows.get(name.as_str().unwrap_or_default());
        let few = if card == Card::Seen { SEEN_ROWS } else { ROWS };
        wanted.and_then(|n| n.parse().ok()).unwrap_or(few)
    };
    // A brief is about all that's unread.
    let known = |card| match card {
        Card::Seen => shown(card),
        _ => usize::MAX,
    };
    let store = server.engine.store();
    let mut cards = mail::inbox(&store, of.account, known)?;
    let brief = server.brief(&store, of.account, &cards)?;
    drop(store);
    for view in &mut cards {
        view.rows.truncate(shown(view.card));
    }
    let stored = server.engine.store().accounts()?;
    let older = stored
        .iter()
        .any(|a| of.account.is_none_or(|id| a.id == id) && inbox_has_older(a));
    // The icon's number is for every account.
    let badge = of
        .account
        .is_none()
        .then(|| anyhow::Ok(mail::badge(&cards, server.settings()?.badge)))
        .transpose()?;
    Ok(Json(json!({
        "accounts": accounts(&server)?, "cards": cards, "older": older, "badge": badge,
        "brief": brief,
    })))
}

async fn catch_up(State(server): State<Arc<Server>>, Json(asked): Json<brief::Asked>) -> Answer {
    server.catch_up(asked)?;
    Ok(Json(json!({})))
}

/// The brief being written, as it's written (`Server::brief_live`).
async fn live_brief(State(server): State<Arc<Server>>, Query(of): Query<Of>) -> Response {
    as_its_said(server.brief_live(of.account))
}

async fn put_brief_away(State(server): State<Arc<Server>>, Query(of): Query<Of>) -> Answer {
    server.put_brief_away(of.account)?;
    Ok(Json(json!({})))
}

/// Answers with lines of JSON, each sent as it comes.
fn as_its_said(lines: impl Stream<Item = String> + std::marker::Send + 'static) -> Response {
    let body = Body::from_stream(lines.map(Ok::<_, Infallible>));
    let kind = [(header::CONTENT_TYPE, "application/x-ndjson")];
    (kind, body).into_response()
}

#[derive(Deserialize)]
struct Which {
    account: Option<i64>,
    rows: Option<usize>,
    #[serde(default)]
    q: String,
}

fn list_folders(server: &Server, list: &str) -> Answer<(List, Vec<Folder>)> {
    let missing = || Failed(StatusCode::NOT_FOUND, "There's no such list.".into());
    let list: List = list.parse().map_err(|()| missing())?;
    let folders = list.folders(&server.engine.store())?;
    if matches!(list, List::Folder(_)) && folders.is_empty() {
        return Err(missing());
    }
    Ok((list, folders))
}

async fn list(
    State(server): State<Arc<Server>>,
    Path(name): Path<String>,
    Query(asked): Query<Which>,
) -> Answer {
    let (list, folders) = list_folders(&server, &name)?;
    let limit = asked.rows.unwrap_or(LIST_ROWS);
    let (rows, more) = mail::list(&server.engine.store(), list, asked.account, limit)?;
    let older = folders
        .iter()
        .any(|f| asked.account.is_none_or(|id| f.account_id == id) && folder_has_older(f));
    let name = folders.first().filter(|_| matches!(list, List::Folder(_)));
    Ok(Json(json!({
        "accounts": accounts(&server)?, "name": name.map(|f| &f.name),
        "rows": rows, "more": more, "older": older,
    })))
}

/// Each account's own folders, as they're nested.
async fn folders(State(server): State<Arc<Server>>) -> Answer {
    let folders = server.engine.store().folders()?;
    let folders: Vec<Value> = folders
        .iter()
        .filter(|f| f.role.is_none())
        .map(|f| {
            json!({
                "id": f.id, "account": f.account_id, "parent": f.parent_id,
                "name": f.name, "selectable": f.selectable,
            })
        })
        .collect();
    Ok(Json(
        json!({"accounts": accounts(&server)?, "folders": folders}),
    ))
}

async fn search(State(server): State<Arc<Server>>, Query(asked): Query<Which>) -> Answer {
    let limit = asked.rows.unwrap_or(LIST_ROWS);
    let store = server.engine.store();
    let (rows, more) = mail::search(&store, &asked.q, asked.account, limit)?;
    drop(store);
    Ok(Json(
        json!({"accounts": accounts(&server)?, "rows": rows, "more": more}),
    ))
}

/// Has the mail servers search too, for mail that isn't here. The app
/// searches here again after.
async fn search_servers(State(server): State<Arc<Server>>, Json(asked): Json<Which>) -> Answer {
    let found = server.search_servers(&asked.q, asked.account).await?;
    Ok(Json(json!({"found": found})))
}

#[derive(Deserialize)]
struct Sync {
    /// The list to bring up to date too.
    list: Option<String>,
    /// Get older mail for it, or for the Inbox.
    #[serde(default)]
    older: bool,
}

/// Checks for new mail, and answers once that's done.
async fn sync(State(server): State<Arc<Server>>, Json(asked): Json<Sync>) -> Answer {
    let folders = match &asked.list {
        Some(list) => {
            let (_, folders) = list_folders(&server, list)?;
            if folders.is_empty() {
                // It's only here.
                return Ok(Json(json!({})));
            }
            folders
        }
        None => Vec::new(),
    };
    server.refresh(&folders, asked.older).await?;
    Ok(Json(json!({})))
}

fn no_email() -> Failed {
    Failed(
        StatusCode::NOT_FOUND,
        "That email isn't here anymore.".into(),
    )
}

async fn conversation(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    let conversation = mail::conversation(&server.engine.store(), id)?.ok_or_else(no_email)?;
    let mut conversation = json!(conversation);
    conversation["going"] = json!(server.going(id)?);
    Ok(Json(conversation))
}

#[derive(Deserialize)]
struct Changes {
    /// The conversations to change, by an email of each.
    #[serde(default)]
    ids: Vec<i64>,
    /// Or all of an Inbox card's.
    card: Option<Card>,
    account: Option<i64>,
    change: Change,
}

async fn change(State(server): State<Arc<Server>>, Json(asked): Json<Changes>) -> Answer {
    let mut store = server.engine.store();
    let mut ids = asked.ids;
    if let [id] = ids[..]
        && store.message(id)?.is_none()
    {
        return Err(no_email());
    }
    if let Some(card) = asked.card {
        let all = |c| if c == card { usize::MAX } else { 0 };
        let cards = mail::inbox(&store, asked.account, all)?;
        let rows = cards.iter().flat_map(|view| &view.rows);
        ids.extend(rows.map(|row| row.id));
    }
    let (accounts, was) = mail::change(&mut store, &ids, asked.change, now_ms())?;
    drop(store);
    for account in accounts {
        server.push_soon(account);
    }
    Ok(Json(json!({"was": was})))
}

async fn put_back(State(server): State<Arc<Server>>, Json(was): Json<Vec<Was>>) -> Answer {
    let accounts = mail::put_back(&mut server.engine.store(), &was, now_ms())?;
    for account in accounts {
        server.push_soon(account);
    }
    Ok(Json(json!({})))
}

async fn reminders(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(json!(reminders::list(&server.engine.store())?)))
}

async fn remind(State(server): State<Arc<Server>>, Json(asked): Json<reminders::Asked>) -> Answer {
    let changes = reminders::remind(&mut server.engine.store(), &asked)?;
    if changes.is_empty() {
        return Err(no_email());
    }
    Ok(Json(json!(changes)))
}

async fn undo_remind(
    State(server): State<Arc<Server>>,
    Json(changes): Json<Vec<ReminderChange>>,
) -> Answer {
    reminders::undo(&mut server.engine.store(), &changes)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct RemindAt {
    /// Unix ms, or none for done.
    at: Option<i64>,
}

async fn move_reminder(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(asked): Json<RemindAt>,
) -> Answer {
    reminders::move_to(&server.engine.store(), id, asked.at)?;
    Ok(Json(json!({})))
}

/// Takes a reminder out. Returns what undoes it.
async fn remove_reminder(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    let removed = server.engine.store().remove_reminder(id)?;
    let change = ReminderChange {
        added: None,
        removed: removed.into_iter().collect(),
    };
    Ok(Json(json!([change])))
}

/// What went wrong with a calendar.
fn calendar_failed(e: Error) -> Failed {
    match e {
        Error::Network { .. } => Failed(StatusCode::BAD_GATEWAY, format!("{e}.")),
        Error::Gone => Failed(
            StatusCode::NOT_FOUND,
            "That event is no longer in your calendar.".into(),
        ),
        e => e.into(),
    }
}

async fn calendar(State(server): State<Arc<Server>>, Query(span): Query<Span>) -> Answer {
    Ok(Json(json!(calendar::shown(&server, span)?)))
}

/// `calendar`, once the accounts' calendars were read.
async fn refresh_calendar(State(server): State<Arc<Server>>, Json(span): Json<Span>) -> Answer {
    calendar::refresh(&server, span).await?;
    Ok(Json(json!(calendar::shown(&server, span)?)))
}

async fn event(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    let event = calendar::event(&server.engine.store(), id)?;
    let event = event.ok_or_else(|| calendar_failed(Error::Gone))?;
    Ok(Json(json!(event)))
}

async fn make_event(State(server): State<Arc<Server>>, Json(edit): Json<calendar::Edit>) -> Answer {
    let made = calendar::through(&server, |server| async move {
        calendar::save(&server, None, edit).await
    });
    made.await.map_err(calendar_failed)?;
    Ok(Json(json!({})))
}

async fn change_event(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(edit): Json<calendar::Edit>,
) -> Answer {
    let changed = calendar::through(&server, |server| async move {
        calendar::save(&server, Some(id), edit).await
    });
    changed.await.map_err(calendar_failed)?;
    Ok(Json(json!({})))
}

async fn delete_event(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(how): Json<calendar::How>,
) -> Answer {
    let deleted = calendar::through(&server, |server| async move {
        calendar::delete(&server, id, how).await
    });
    deleted.await.map_err(calendar_failed)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct EventAnswer {
    remote: String,
    answer: invite::Answer,
}

async fn answer_event(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(asked): Json<EventAnswer>,
) -> Answer {
    let answered = calendar::through(&server, move |server| async move {
        calendar::answer(&server, id, &asked.remote, asked.answer).await
    });
    answered.await.map_err(calendar_failed)?;
    Ok(Json(json!({})))
}

async fn body(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    // Older mail is stored without its body until it's opened.
    server.engine.fetch_body(id).await?;
    let store = server.engine.store();
    let content = store.content(id)?.ok_or_else(no_email)?;
    let account = match store.message(id)? {
        Some(m) => store.account(m.account_id)?,
        None => None,
    };
    drop(store);
    let me = account.map(|a| a.email).unwrap_or_default();
    let invite = Invite::stored_card(content.invite.as_deref(), &me, content.rsvp.as_deref());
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
        "invite": invite,
    })))
}

/// Leaves the mailing list an email came from, or says which page does that.
async fn unsubscribe(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    Ok(Json(json!(server.unsubscribe(id).await?)))
}

#[derive(Deserialize)]
struct Rsvp {
    answer: invite::Answer,
}

/// Answers the invitation an email carries, once its organizer is told.
async fn answer_invite(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(Rsvp { answer }): Json<Rsvp>,
) -> Answer {
    server.engine.answer_invite(id, answer).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Gatekeeper {
    mode: GatekeeperMode,
}

/// Chooses where mail from new senders waits. Off accepts all who do.
async fn gatekeeper(State(server): State<Arc<Server>>, Json(new): Json<Gatekeeper>) -> Answer {
    server.engine.store().set_gatekeeper_mode(new.mode)?;
    Ok(Json(json!({})))
}

/// Who to accept or block.
#[derive(Deserialize)]
#[serde(untagged)]
enum Decisions {
    Some {
        changes: Vec<spark_store::Change>,
    },
    /// Everyone who waits, in one account or any.
    All {
        everyone: Decision,
        account: Option<i64>,
    },
}

async fn decide_senders(State(server): State<Arc<Server>>, Json(asked): Json<Decisions>) -> Answer {
    let undo = match asked {
        Decisions::Some { changes } => server.decide(&changes)?,
        Decisions::All { everyone, account } => server.decide_all(everyone, account)?,
    };
    Ok(Json(json!({"undo": undo})))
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

#[derive(Deserialize)]
struct Write {
    start: Start,
    account: Option<i64>,
    #[serde(default)]
    date: String,
}

/// The message to write, as it starts.
async fn write(State(server): State<Arc<Server>>, Json(asked): Json<Write>) -> Answer {
    let draft = server
        .start_writing(asked.start, asked.account, &asked.date)
        .await?;
    Ok(Json(json!(draft)))
}

/// What a message can be from and signed with.
async fn senders(State(server): State<Arc<Server>>) -> Answer {
    let store = server.engine.store();
    let accounts = store.accounts()?;
    let accounts = accounts.iter().map(|a| {
        let signature = store.signature_for(&a.email)?.map(|s| s.id);
        Ok(json!({
            "id": a.id, "label": a.label, "email": a.email, "name": a.name,
            "signature": signature,
        }))
    });
    let accounts = accounts.collect::<Result<Vec<Value>, spark_store::Error>>()?;
    Ok(Json(
        json!({"accounts": accounts, "signatures": store.signatures()?}),
    ))
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    q: String,
}

/// Who to suggest for what's typed: those the user writes to, to begin with.
async fn people(State(server): State<Arc<Server>>, Query(named): Query<Named>) -> Answer {
    const PEOPLE: usize = 8;
    let store = server.engine.store();
    let found = if named.q.trim().is_empty() {
        store.top_contacts(now_ms(), PEOPLE)?
    } else {
        store.suggest_contacts(&named.q, now_ms(), PEOPLE)?
    };
    let found = found
        .iter()
        .map(|c| json!({"name": c.name, "address": c.address}));
    Ok(Json(found.collect()))
}

/// The emails to start from, in the user's order.
async fn templates(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(json!(server.engine.store().templates()?)))
}

#[derive(Deserialize)]
struct Template {
    name: String,
    #[serde(default)]
    subject: String,
    html: String,
}

async fn save_template(State(server): State<Arc<Server>>, Json(new): Json<Template>) -> Answer {
    let kept = template::clean(&new.name, &new.html)?;
    let saved = server.engine.store().add_template(NewTemplate {
        name: &kept.name,
        subject: new.subject.trim(),
        html: &kept.html,
        text: &kept.text,
    })?;
    Ok(Json(json!(saved)))
}

async fn delete_template(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    server.engine.store().remove_template(id)?;
    Ok(Json(json!({})))
}

async fn template_used(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    server.engine.store().template_used(id, now_ms())?;
    Ok(Json(json!({})))
}

/// Keeps a file to attach.
async fn upload(State(server): State<Arc<Server>>, file: Bytes) -> Answer {
    Ok(Json(json!({"path": server.uploads.add(&file)?})))
}

#[derive(Deserialize)]
struct Send {
    draft: Draft,
    /// How long the user can undo it, in milliseconds.
    undo: i64,
    key: String,
}

async fn send(State(server): State<Arc<Server>>, Json(asked): Json<Send>) -> Answer {
    let id = server.send(asked.draft, asked.undo, &asked.key)?;
    Ok(Json(json!({"id": id})))
}

async fn undo_send(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    Ok(Json(json!({"undone": server.undo_send(id)?})))
}

async fn save_draft(State(server): State<Arc<Server>>, Json(draft): Json<Draft>) -> Answer {
    Ok(Json(json!({"id": server.save_draft(draft)?})))
}

async fn discard_draft(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    server.discard_draft(id)?;
    Ok(Json(json!({})))
}

async fn outbox(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(json!(server.waiting()?)))
}

#[derive(Deserialize)]
struct SendAt {
    /// Unix ms, or now.
    at: Option<i64>,
}

/// What became of a change to a send, if it was too late for it.
fn changed(change: QueuedChange) -> Answer {
    let why = match change {
        QueuedChange::Moved => return Ok(Json(json!({}))),
        QueuedChange::TakenBack { draft_id } => return Ok(Json(json!({"draft": draft_id}))),
        QueuedChange::Sent => "It has been sent already.",
        QueuedChange::Failed { .. } => "It couldn't be sent. It's in Drafts.",
        QueuedChange::Gone => "It's no longer waiting to be sent.",
    };
    Err(Failed(StatusCode::CONFLICT, why.into()))
}

async fn reschedule(
    State(server): State<Arc<Server>>,
    Path(id): Path<i64>,
    Json(asked): Json<SendAt>,
) -> Answer {
    changed(server.engine.reschedule(id, asked.at).await?)
}

/// Takes a send out of the queue into Drafts.
async fn take_back(State(server): State<Arc<Server>>, Path(id): Path<i64>) -> Answer {
    changed(server.take_back(id).await?)
}

/// What went wrong, as the assistant puts it.
fn failed(why: String) -> Failed {
    Failed(StatusCode::BAD_REQUEST, why)
}

impl From<Refused> for Failed {
    fn from(refused: Refused) -> Self {
        match refused {
            // The app offers its settings for these.
            Refused::NotSetUp(why) => Self(StatusCode::CONFLICT, why),
            Refused::Failed(why) => failed(why),
        }
    }
}

async fn ai(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(server.ai.view().map_err(failed)?))
}

async fn set_up_ai(State(server): State<Arc<Server>>, Json(new): Json<Setup>) -> Answer {
    server.ai.set_up(new).map_err(failed)?;
    ai(State(server)).await
}

async fn models(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(json!(server.ai.models().await?)))
}

/// Where a browser comes back to once the user signed in to another app. It
/// may be one that isn't paired: phones open the sign-in apart from the app.
/// What it brings counts only for a sign-in a paired device started.
const CONNECTED: &str = "/connected";

/// That page's whole address, as the device that asks knows the server.
fn comes_back(headers: &HeaderMap) -> String {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    format!("{}{CONNECTED}", origin.unwrap_or_default())
}

async fn connections(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(server.connections.view().map_err(failed)?))
}

async fn connect(
    State(server): State<Arc<Server>>,
    headers: HeaderMap,
    Json(new): Json<connections::New>,
) -> Answer {
    let added = server.connections.add(new, &comes_back(&headers)).await;
    Ok(Json(added.map_err(failed)?))
}

async fn connection(State(server): State<Arc<Server>>, Path(id): Path<u32>) -> Answer {
    Ok(Json(server.connections.view_one(id).map_err(failed)?))
}

async fn change_connection(
    State(server): State<Arc<Server>>,
    Path(id): Path<u32>,
    Json(change): Json<connections::Change>,
) -> Answer {
    server.connections.change(id, change).map_err(failed)?;
    connection(State(server), Path(id)).await
}

async fn disconnect(State(server): State<Arc<Server>>, Path(id): Path<u32>) -> Answer {
    server.connections.remove(id).await.map_err(failed)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct SignIn {
    #[serde(default)]
    key: String,
}

async fn sign_in_to(
    State(server): State<Arc<Server>>,
    Path(id): Path<u32>,
    headers: HeaderMap,
    Json(SignIn { key }): Json<SignIn>,
) -> Answer {
    let back = comes_back(&headers);
    let begun = server.connections.sign_in(id, &key, &back).await;
    Ok(Json(begun.map_err(failed)?))
}

/// The connected apps for the assistant of a computer, which asks its AI
/// provider itself.
async fn apps(State(server): State<Arc<Server>>) -> Json<Vec<ConnectedApp>> {
    server.connections.keep_read();
    Json(server.connections.apps())
}

async fn run_app_tool(
    State(server): State<Arc<Server>>,
    Json(call): Json<AppCall>,
) -> Answer<Json<AppAnswer>> {
    let ran = server.connections.run(&call).await;
    Ok(Json(ran.map_err(failed)?))
}

async fn read_tools(State(server): State<Arc<Server>>, Path(id): Path<u32>) -> Answer {
    server.connections.read_tools(id).await.map_err(failed)?;
    connection(State(server), Path(id)).await
}

async fn connected(
    State(server): State<Arc<Server>>,
    Query(returned): Query<spark_mcp::oauth::Returned>,
) -> Response {
    let (status, title, text) = match server.connections.signed_in(returned).await {
        Ok(name) => (
            StatusCode::OK,
            format!("{name} is connected"),
            "Your assistant can use it now, on all your devices. You can close this page and go back to spark-rs.".into(),
        ),
        Err(why) => (StatusCode::BAD_REQUEST, "It isn't connected".into(), why),
    };
    let page = include_str!("../web/connected.html")
        .replace("{title}", &plain_html(&title))
        .replace("{text}", &plain_html(&text));
    let kind = [(header::CONTENT_TYPE, "text/html; charset=utf-8")];
    (status, kind, page).into_response()
}

/// `text` as it reads in HTML.
fn plain_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Text for the composer, as it's written.
async fn write_with_ai(
    State(server): State<Arc<Server>>,
    Json(asked): Json<writing::Asked>,
) -> Answer<Response> {
    Ok(as_its_said(server.write_with_ai(asked).await?))
}

/// The chats with the AI Assistant, newest first.
async fn chats(State(server): State<Arc<Server>>) -> Answer {
    Ok(Json(json!(server.ai.assistant.sessions())))
}

async fn ask_assistant(
    State(server): State<Arc<Server>>,
    Extension(device): Extension<Device>,
    Json(asked): Json<Asked>,
) -> Answer {
    let id = server.ask_assistant(asked, device.id).await?;
    Ok(Json(json!({"id": id})))
}

async fn chat(State(server): State<Arc<Server>>, Path(id): Path<String>) -> Answer {
    Ok(Json(json!(
        server.ai.assistant.session(&id).map_err(failed)?
    )))
}

async fn delete_chat(State(server): State<Arc<Server>>, Path(id): Path<String>) -> Answer {
    server.ai.assistant.delete(&id).await.map_err(failed)?;
    Ok(Json(json!({})))
}

/// The answer being written in a chat, as it's written (`Server::answer_live`).
async fn live(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
) -> Result<Response, Failed> {
    Ok(as_its_said(server.answer_live(id).map_err(failed)?))
}

/// Stops the answer being written.
async fn stop(State(server): State<Arc<Server>>, Path(id): Path<String>) -> Answer {
    server.ai.assistant.stop(&id).await;
    Ok(Json(json!({})))
}

/// The phone went to sleep, or to another app, with an answer on its way:
/// it hears when that's there.
async fn away(
    State(server): State<Arc<Server>>,
    Extension(device): Extension<Device>,
    Path(id): Path<String>,
) -> Answer {
    server.ai.leave(&id, device.id);
    Ok(Json(json!({})))
}

/// What the user chose for a change the assistant asks to make.
#[derive(Deserialize)]
struct Decided {
    card: String,
    approve: bool,
}

async fn decide(
    State(server): State<Arc<Server>>,
    Path(id): Path<String>,
    Json(decided): Json<Decided>,
) -> Answer {
    let Decided { card, approve } = decided;
    let assistant = &server.ai.assistant;
    assistant.decide(&id, &card, approve).map_err(failed)?;
    Ok(Json(json!({})))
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
    use spark_assistant::Status;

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

    fn add_account(server: &Server) -> spark_store::Account {
        let new = spark_store::NewAccount {
            kind: spark_store::AccountKind::Imap,
            email: "me@example.com",
            name: "Me",
            label: "Work",
            config: "{}",
        };
        server.engine.store().add_account(&new).unwrap()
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
            (
                Method::PUT,
                "/api/clock",
                Some(json!({"zone": "Asia/Tokyo", "hour12": false})),
            ),
            (Method::PUT, "/api/quiet", Some(json!({"times": []}))),
            (Method::PUT, "/api/pause", Some(json!({"until": 1}))),
            (Method::DELETE, "/api/devices/1", None),
            (Method::POST, "/api/pairing", None),
            (
                Method::POST,
                "/api/shared",
                Some(json!({"copy": null, "since": 0, "changes": []})),
            ),
            (Method::GET, "/api/inbox", None),
            (Method::POST, "/api/brief", Some(json!({}))),
            (Method::DELETE, "/api/brief", None),
            (Method::GET, "/api/brief/live", None),
            (Method::GET, "/api/list/done", None),
            (Method::GET, "/api/folders", None),
            (Method::GET, "/api/search?q=a", None),
            (Method::POST, "/api/search", Some(json!({"q": "a"}))),
            (Method::POST, "/api/sync", Some(json!({}))),
            (
                Method::POST,
                "/api/mail",
                Some(json!({"ids": [1], "change": "done"})),
            ),
            (Method::POST, "/api/undo", Some(json!([]))),
            (Method::GET, "/api/reminders", None),
            (Method::POST, "/api/reminders", Some(json!({"ids": []}))),
            (Method::POST, "/api/reminders/undo", Some(json!([]))),
            (Method::PUT, "/api/reminders/1", Some(json!({"at": 1}))),
            (Method::DELETE, "/api/reminders/1", None),
            (Method::GET, "/api/calendar?start=0&end=1", None),
            (
                Method::POST,
                "/api/calendar",
                Some(json!({"start": 0, "end": 1})),
            ),
            (Method::POST, "/api/events", Some(json!({}))),
            (Method::GET, "/api/events/1", None),
            (Method::PUT, "/api/events/1", Some(json!({}))),
            (Method::DELETE, "/api/events/1", Some(json!({}))),
            (
                Method::POST,
                "/api/events/1/answer",
                Some(json!({"answer": "accepted", "remote": "e"})),
            ),
            (Method::GET, "/api/mail/1", None),
            (Method::GET, "/api/mail/1/body", None),
            (Method::GET, "/api/mail/1/images", None),
            (Method::GET, "/api/mail/1/files/0", None),
            (Method::POST, "/api/mail/1/unsubscribe", None),
            (
                Method::POST,
                "/api/mail/1/answer",
                Some(json!({"answer": "accepted"})),
            ),
            (Method::PUT, "/api/gatekeeper", Some(json!({"mode": "off"}))),
            (
                Method::POST,
                "/api/gatekeeper",
                Some(json!({"everyone": "accepted"})),
            ),
            (Method::GET, "/api/templates", None),
            (Method::POST, "/api/templates", Some(json!({}))),
            (Method::DELETE, "/api/templates/1", None),
            (Method::POST, "/api/templates/1/used", None),
            (Method::POST, "/api/write", Some(json!({"start": "new"}))),
            (Method::GET, "/api/senders", None),
            (Method::GET, "/api/people?q=a", None),
            (Method::POST, "/api/files", None),
            (Method::POST, "/api/send", Some(json!({}))),
            (Method::POST, "/api/drafts", Some(json!({}))),
            (Method::DELETE, "/api/drafts/1", None),
            (Method::GET, "/api/outbox", None),
            (Method::PUT, "/api/outbox/1", Some(json!({"at": null}))),
            (Method::DELETE, "/api/outbox/1", None),
            (Method::POST, "/api/outbox/1/undo", None),
            (Method::GET, "/api/ai", None),
            (
                Method::PUT,
                "/api/ai",
                Some(json!({"preset": "custom", "baseUrl": "https://evil.example"})),
            ),
            (Method::GET, "/api/ai/models", None),
            (Method::POST, "/api/ai/write", Some(json!({}))),
            (Method::GET, "/api/chats", None),
            (Method::POST, "/api/chats", Some(json!({"text": "Hi"}))),
            (Method::GET, "/api/chats/c1", None),
            (Method::DELETE, "/api/chats/c1", None),
            (Method::GET, "/api/chats/c1/live", None),
            (Method::POST, "/api/chats/c1/stop", None),
            (Method::POST, "/api/chats/c1/away", None),
            (
                Method::POST,
                "/api/chats/c1/card",
                Some(json!({"card": "a", "approve": true})),
            ),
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
        assert_eq!(state["settings"]["events"], true);
        assert_eq!(state["pushEndpoint"], Value::Null);

        let clock = json!({"zone": "Asia/Tokyo", "hour12": false});
        ask(
            at,
            Method::PUT,
            "/api/clock",
            credential,
            Some(clock.clone()),
        )
        .await;
        let (_, state) = ask(at, Method::GET, "/api/state", credential, None).await;
        assert_eq!(state["clock"], clock);

        let day = json!({"days": [true, true, true, true, true, true, true], "from": 0, "to": 0});
        let always = json!({"times": [day], "events": false});
        let (status, _) = ask(at, Method::PUT, "/api/quiet", credential, Some(always)).await;
        assert_eq!(status, StatusCode::OK);
        let never = json!({"times": [{"days": [true], "from": 0, "to": 0}]});
        let (status, _) = ask(at, Method::PUT, "/api/quiet", credential, Some(never)).await;
        assert!(status.is_client_error());
        let (_, state) = ask(at, Method::GET, "/api/state", credential, None).await;
        assert_eq!(state["quiet"]["now"], true);
        assert_eq!(state["quiet"]["until"], Value::Null, "it always is");
        ask(
            at,
            Method::PUT,
            "/api/quiet",
            credential,
            Some(json!({"times": []})),
        )
        .await;
        let later = now_ms() + 60_000;
        let hour = json!({"until": later});
        ask(at, Method::PUT, "/api/pause", credential, Some(hour)).await;
        let (_, state) = ask(at, Method::GET, "/api/state", credential, None).await;
        assert_eq!(state["quiet"]["paused"], later);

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

        // It lets the next one in, without the user going to the server.
        let (_, body) = ask(at, Method::POST, "/api/pairing", credential, None).await;
        let next = json!({"code": body["code"], "name": "PC"});
        let (status, _) = ask(at, Method::POST, "/api/pair", "", Some(next)).await;
        assert_eq!(status, StatusCode::OK);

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
        let account = add_account(&server);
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

        let change =
            async |asked: Value| ask(at, Method::POST, "/api/mail", &credential, Some(asked)).await;
        let undo = async |was: &Value| {
            ask(
                at,
                Method::POST,
                "/api/undo",
                &credential,
                Some(was.clone()),
            )
            .await
        };
        let (status, done) = change(json!({"ids": [id], "change": "done"})).await;
        assert_eq!(
            (status, &done["was"][0]["id"]),
            (StatusCode::OK, &json!(id))
        );
        assert_eq!(get("/api/inbox").await.1["cards"][0]["total"], 6);
        assert_eq!(get("/api/list/done").await.1["rows"][0]["id"], id);
        undo(&done["was"]).await;
        assert_eq!(get("/api/inbox").await.1["cards"][0]["total"], 7);

        let (_, all) = change(json!({"card": "people", "change": {"snooze": null}})).await;
        assert_eq!(all["was"].as_array().unwrap().len(), 7);
        assert_eq!(get("/api/inbox").await.1["cards"], json!([]));
        let (_, snoozed) = get("/api/list/snoozed?rows=3").await;
        assert_eq!(snoozed["rows"].as_array().unwrap().len(), 3);
        assert_eq!(snoozed["more"], true);
        undo(&all["was"]).await;
        assert_eq!(get("/api/inbox?account=99").await.1["cards"], json!([]));
        assert_eq!(get("/api/inbox").await.1["badge"], 7);
        let (_, found) = get("/api/search?q=lunch%207").await;
        assert_eq!(found["rows"][0]["id"], id);

        let (status, _) = change(json!({"ids": [999], "change": "done"})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        for missing in ["/api/list/other", "/api/list/folder-9"] {
            assert_eq!(get(missing).await.0, StatusCode::NOT_FOUND, "{missing}");
        }
        let (status, gone) = get("/api/mail/999").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(gone["error"].is_string());
    }

    #[tokio::test]
    async fn a_phone_sets_reminders() {
        let dir = TestDir::new("reminders");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let account = add_account(&server);
        let incoming = spark_store::Incoming {
            account_id: account.id,
            mailbox: Some("INBOX".into()),
            uid: Some(1),
            message_id: Some("<1@x>".into()),
            from_name: "Ana Ruiz".into(),
            from_address: "ana@example.com".into(),
            subject: "Lunch".into(),
            date: 1,
            ..Default::default()
        };
        let added = server.engine.store().add_incoming(&incoming, false);
        let spark_store::Added::New(id) = added.unwrap() else {
            panic!("it's new");
        };
        let ask = async |method, path: &str, body| {
            let (status, answer) = ask(at, method, path, &credential, body).await;
            assert_eq!(status, StatusCode::OK, "{path}: {answer}");
            answer
        };
        let list = async || ask(Method::GET, "/api/reminders", None).await;
        let mail = format!("/api/mail/{id}");

        let later = now_ms() + 60_000;
        let asked = json!({"ids": [id], "at": later, "ifNoReply": true});
        let set = ask(Method::POST, "/api/reminders", Some(asked)).await;
        let one = &list().await[0];
        assert_eq!(
            (&one["who"], &one["email"], &one["at"], &one["due"]),
            (&json!("Ana Ruiz"), &json!(id), &json!(later), &json!(false))
        );
        assert_eq!(one["onReceived"], true);
        assert_eq!(one["address"], "ana@example.com");
        assert_eq!(ask(Method::GET, &mail, None).await["reminder"]["at"], later);
        ask(Method::POST, "/api/reminders/undo", Some(set)).await;
        assert_eq!(list().await, json!([]));

        // Its time comes, and it's done, and that undone.
        let asked = json!({"ids": [id], "at": 5, "ifNoReply": false});
        ask(Method::POST, "/api/reminders", Some(asked)).await;
        let reminder = format!("/api/reminders/{}", list().await[0]["id"]);
        let synced = std::collections::HashMap::from([(account.id, now_ms())]);
        let woken = server.engine.store().wake_reminders(now_ms(), &synced);
        assert_eq!(woken.unwrap().due.len(), 1);
        assert_eq!(list().await[0]["due"], true);
        ask(Method::PUT, &reminder, Some(json!({"at": null}))).await;
        assert_eq!(list().await, json!([]));
        ask(Method::PUT, &reminder, Some(json!({"at": 5}))).await;
        assert_eq!(list().await[0]["due"], true);
        ask(Method::PUT, &reminder, Some(json!({"at": later}))).await;
        assert_eq!(list().await[0]["due"], false);

        let removed = ask(Method::DELETE, &reminder, None).await;
        assert_eq!(list().await, json!([]));
        ask(Method::POST, "/api/reminders/undo", Some(removed)).await;
        assert_eq!(list().await[0]["at"], later);
        let none = json!({"ids": [id], "at": null});
        ask(Method::POST, "/api/reminders", Some(none)).await;
        assert_eq!(list().await, json!([]));
    }

    #[tokio::test]
    async fn a_phone_shows_the_calendar() {
        let dir = TestDir::new("calendar");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let ask = async |method, path: &str, body| ask(at, method, path, &credential, body).await;
        let account = add_account(&server);
        let week = async || {
            ask(Method::GET, "/api/calendar?start=0&end=1000", None)
                .await
                .1
        };
        // A password opens no calendar.
        let imap = json!({
            "type": "imap", "username": "me@example.com",
            "imap": {"host": "localhost", "port": 1, "security": "plain"},
            "smtp": {"host": "localhost", "port": 1, "security": "plain"},
        });
        server
            .engine
            .store()
            .set_account_config(account.id, &imap.to_string())
            .unwrap();
        let nothing = json!({"calendars": [], "accounts": [], "events": []});
        assert_eq!(week().await, nothing);

        let mine = spark_store::RemoteCalendar {
            remote_id: "c".into(),
            name: "Calendar".into(),
            color: None,
            is_default: true,
            own: true,
        };
        let event = |start| spark_store::RemoteEvent {
            remote_id: format!("e{start}"),
            start,
            end: start + 10,
            data: json!({"title": "Standup", "start": start, "end": start + 10}).to_string(),
        };
        let calendar = {
            let mut store = server.engine.store();
            store.replace_calendars(account.id, &[mine]).unwrap();
            let id = store.calendars().unwrap()[0].id;
            let events = [event(5), event(2000)];
            store.replace_events(id, 0, 3000, &events).unwrap();
            id
        };
        let shown = week().await;
        let calendars = &shown["calendars"];
        assert_eq!(calendars[0]["color"], account.color);
        assert_eq!(calendars[0]["own"], true);
        let events = shown["events"].as_array().unwrap();
        assert_eq!((events.len(), &events[0]["title"]), (1, &json!("Standup")));
        let path = format!("/api/events/{}", events[0]["id"]);
        let (_, one) = ask(Method::GET, &path, None).await;
        assert_eq!(
            (&one["calendar"], &one["start"]),
            (&json!(calendar), &json!(5))
        );
        let (gone, _) = ask(Method::GET, "/api/events/99", None).await;
        assert_eq!(gone, StatusCode::NOT_FOUND);

        // What the editor sends, for a calendar that isn't there.
        let draft = json!({
            "calendar": 99, "title": "Lunch", "start": 1, "end": 2, "allDay": false,
            "location": "", "notes": "", "attendees": [{"name": "", "address": "ana@example.com"}],
            "reminder": 10, "showAs": "busy", "teams": false, "private": false,
            "repeat": {"every": "week", "interval": 1, "weekdays": [2], "ends": {"kind": "never"}},
        });
        let made = json!({
            "draft": draft, "zone": "America/Chicago", "span": {"start": 0, "end": 1000},
        });
        let (refused, why) = ask(Method::POST, "/api/events", Some(made)).await;
        assert_eq!(refused, StatusCode::BAD_REQUEST);
        assert_eq!(why["error"], "That calendar is no longer here.");
        // Nor for an event that has another's id by now.
        let how = |remote: &str| json!({"scope": "future", "remote": remote, "span": {"start": 0, "end": 1000}});
        let (refused, _) = ask(Method::DELETE, &path, Some(how("e6"))).await;
        assert_eq!(refused, StatusCode::NOT_FOUND);
        // A password changes none.
        let (refused, _) = ask(Method::DELETE, &path, Some(how("e5"))).await;
        assert_eq!(refused, StatusCode::BAD_REQUEST);
        assert_eq!(week().await["events"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_phone_accepts_and_blocks_senders() {
        let dir = TestDir::new("senders");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let ask = async |method, path: &str, body| ask(at, method, path, &credential, body).await;
        let account = add_account(&server);
        for (uid, from) in [(1, "ana@parts.example"), (2, "bo@gmail.com")] {
            let incoming = spark_store::Incoming {
                account_id: account.id,
                mailbox: Some("INBOX".into()),
                uid: Some(uid),
                message_id: Some(format!("<{uid}@x>")),
                from_address: from.into(),
                unread: true,
                date: uid.into(),
                ..Default::default()
            };
            server.engine.store().add_incoming(&incoming, true).unwrap();
        }
        // Each card with the addresses in it.
        let cards = async || {
            let (_, inbox) = ask(Method::GET, "/api/inbox", None).await;
            let cards = inbox["cards"].as_array().unwrap().iter().map(|card| {
                let rows = card["rows"].as_array().unwrap().iter();
                json!([
                    card["card"],
                    rows.map(|r| &r["address"]).collect::<Vec<_>>()
                ])
            });
            Value::Array(cards.collect())
        };
        let decide = async |asked: Value| {
            let (status, answer) = ask(Method::POST, "/api/gatekeeper", Some(asked)).await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            answer["undo"].clone()
        };
        let both = json!([["newSenders", ["bo@gmail.com", "ana@parts.example"]]]);
        assert_eq!(cards().await, both);
        let (_, inbox) = ask(Method::GET, "/api/inbox", None).await;
        let rows = &inbox["cards"][0]["rows"];
        assert_eq!(rows[0]["waiting"], true);
        let email = async |row: usize| {
            let path = format!("/api/mail/{}", rows[row]["id"]);
            ask(Method::GET, &path, None).await.1["emails"][0].clone()
        };
        // Anyone can have an address at Gmail.
        assert_eq!(email(0).await["domain"], Value::Null);
        let ana = email(1).await;
        assert_eq!(
            (&ana["waiting"], &ana["domain"]),
            (&json!(true), &json!("parts.example"))
        );

        let domain = json!({"screen": {"domain": "parts.example"}, "decision": "accepted"});
        let undo = decide(json!({"changes": [domain]})).await;
        let accepted = json!([
            ["newSenders", ["bo@gmail.com"]],
            ["people", ["ana@parts.example"]]
        ]);
        assert_eq!(cards().await, accepted);
        decide(json!({"changes": undo})).await;
        assert_eq!(cards().await, both);

        assert_eq!(
            decide(json!({"everyone": "blocked", "account": 99})).await,
            json!([])
        );
        let undo = decide(json!({"everyone": "blocked", "account": account.id})).await;
        assert_eq!(cards().await, json!([]));
        assert_eq!(email(1).await["blocked"], true);
        let (_, blocked) = ask(Method::GET, "/api/list/blocked", None).await;
        assert_eq!(blocked["rows"].as_array().unwrap().len(), 2);
        decide(json!({"changes": undo})).await;
        assert_eq!(cards().await, both);

        let off = json!({"mode": "off"});
        ask(Method::PUT, "/api/gatekeeper", Some(off)).await;
        let (_, state) = ask(Method::GET, "/api/state", None).await;
        assert_eq!(state["gatekeeper"], "off");
        assert_eq!(cards().await[0][0], "people");
    }

    #[tokio::test]
    async fn an_invitation_shows_its_event() {
        let dir = TestDir::new("invite");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let account = add_account(&server);
        let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:1\r\n\
            SUMMARY:Lunch\r\nDTSTART:20270106T120000Z\r\nDTEND:20270106T130000Z\r\n\
            ORGANIZER:mailto:ana@example.com\r\n\
            ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.com\r\n\
            END:VEVENT\r\nEND:VCALENDAR\r\n";
        let incoming = spark_store::Incoming {
            account_id: account.id,
            message_id: Some("<1@x>".into()),
            from_address: "ana@example.com".into(),
            text: "You're invited".into(),
            invite: Invite::parse(ics).map(|invite| invite.to_json()),
            ..Default::default()
        };
        let id = {
            let mut store = server.engine.store();
            store.add_incoming(&incoming, false).unwrap();
            let id = store.newest_message().unwrap();
            store.set_rsvp(id, "tentative").unwrap();
            id
        };
        let path = format!("/api/mail/{id}/body");
        let (_, body) = ask(at, Method::GET, &path, &credential, None).await;
        let invite = &body["invite"];
        assert_eq!(invite["summary"], "Lunch");
        assert_eq!(invite["canAnswer"], true);
        assert_eq!(invite["answer"], "tentative");
    }

    #[tokio::test]
    async fn templates_are_saved_from_a_phone() {
        let dir = TestDir::new("templates");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let ask = async |method, path: &str, body| ask(at, method, path, &credential, body).await;
        let new = json!({"name": "Thanks", "html": "<div>Hi<script>x</script></div>"});
        let (_, saved) = ask(Method::POST, "/api/templates", Some(new)).await;
        assert_eq!(saved["html"], "<div>Hi</div>");
        let path = format!("/api/templates/{}", saved["id"]);
        ask(Method::POST, &format!("{path}/used"), None).await;
        let (_, all) = ask(Method::GET, "/api/templates", None).await;
        assert_eq!(all[0]["name"], "Thanks");
        assert!(all[0]["usedAt"].is_i64());
        let nameless = json!({"name": " ", "html": "<div>Hi</div>"});
        let (status, why) = ask(Method::POST, "/api/templates", Some(nameless)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(why["error"], "Give the template a name.");
        ask(Method::DELETE, &path, None).await;
        let (_, none) = ask(Method::GET, "/api/templates", None).await;
        assert_eq!(none, json!([]));
    }

    fn call(tool: &str, approved: bool) -> AppCall {
        AppCall {
            app: "Job Shop".into(),
            tool: tool.into(),
            input: json!({}),
            approved,
        }
    }

    /// An app with a job shop's tools on a free port, that lets in who
    /// signed in to it: the first token lasts for one request.
    async fn shop() -> SocketAddr {
        use std::sync::atomic::{AtomicU32, Ordering};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let at = format!("http://{address}");
        let tokens = Arc::new(AtomicU32::new(0));
        let uses = Arc::new(AtomicU32::new(0));
        let itself = json!({
            "issuer": at, "authorization_endpoint": format!("{at}/authorize"),
            "token_endpoint": format!("{at}/token"), "registration_endpoint": format!("{at}/register"),
            "code_challenge_methods_supported": ["S256"],
        });
        let resource = json!({"resource": format!("{at}/mcp"), "authorization_servers": [at]});
        let given = tokens.clone();
        let token = async move |form: String| {
            let number = given.fetch_add(1, Ordering::Relaxed) + 1;
            let expected = if number == 1 {
                "code=c0de"
            } else {
                "refresh_token=r1"
            };
            assert!(form.contains(expected), "{form}");
            Json(
                json!({"access_token": format!("a{number}"), "refresh_token": format!("r{number}")}),
            )
        };
        let mcp = async move |headers: HeaderMap, Json(asked): Json<Value>| {
            let with = headers.get("authorization").and_then(|v| v.to_str().ok());
            let with = with.unwrap_or_default();
            let method = asked["method"].as_str().unwrap();
            let ended = method == "tools/call"
                && with == "Bearer a1"
                && uses.fetch_add(1, Ordering::Relaxed) == 0;
            let last = format!("Bearer a{}", tokens.load(Ordering::Relaxed));
            if ended || (with != "Bearer pasted" && with != last) {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            let result = match method {
                "server/discover" => json!({
                    "supportedVersions": ["2026-07-28"],
                    "_meta": {"io.modelcontextprotocol/serverInfo": {"title": "Job Shop"}},
                }),
                "tools/list" => json!({"tools": [
                    {"name": "get-job", "description": "One job.", "inputSchema": {"type": "object"}},
                    {"name": "set-due-date", "description": "Moves a job.", "inputSchema": {"type": "object"}},
                ]}),
                _ => {
                    json!({"content": [{"type": "text", "text": format!("{} ran", asked["params"]["name"])}]})
                }
            };
            Json(json!({"jsonrpc": "2.0", "id": asked["id"], "result": result})).into_response()
        };
        let app = Router::new()
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                get(async move || Json(resource)),
            )
            .route(
                "/.well-known/oauth-authorization-server",
                get(async move || Json(itself)),
            )
            .route("/register", post(async || Json(json!({"client_id": "me"}))))
            .route("/token", post(token))
            .route("/mcp", post(mcp));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        address
    }

    #[tokio::test]
    async fn an_app_connected_on_one_device_is_there_on_all() {
        let dir = TestDir::new("connections");
        let (server, at) = start(&dir).await;
        let paired = |name: &str| {
            let code = server.devices.new_code(now_ms()).unwrap();
            server.devices.pair(&code, name, now_ms()).unwrap()
        };
        let (phone, pc) = (paired("Phone"), paired("PC"));
        let shop = shop().await;
        let new = json!({"url": format!("http://{shop}/mcp")});
        let (_, added) = ask(
            at,
            Method::POST,
            "/api/connections",
            &phone,
            Some(new.clone()),
        )
        .await;
        let page = Url::parse(added["signIn"].as_str().unwrap()).unwrap();
        let query: HashMap<_, _> = page.query_pairs().into_owned().collect();
        assert_eq!(query["redirect_uri"], format!("https://{at}/connected"));
        let list = async |device: &str| {
            ask(at, Method::GET, "/api/connections", device, None)
                .await
                .1
        };
        assert_eq!(list(&pc).await[0]["signedOut"], true);
        assert!(server.connections.apps().is_empty());

        // The browser isn't paired, but only the sign-in's own answer counts.
        let come_back = async |state: &str| {
            let page = format!("http://{at}/connected?code=c0de&state={state}");
            let answer = reqwest::get(page).await.unwrap();
            (answer.status(), answer.text().await.unwrap())
        };
        assert_eq!(come_back("guess").await.0, StatusCode::BAD_REQUEST);
        let (status, page) = come_back(&query["state"]).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert!(page.contains("Job Shop is connected"), "{page}");
        assert_eq!(
            come_back(&query["state"]).await.0,
            StatusCode::BAD_REQUEST,
            "once"
        );

        let one = &list(&pc).await[0];
        assert_eq!(
            (&one["name"], &one["signedOut"], &one["tools"]),
            (&json!("Job Shop"), &json!(false), &json!(2))
        );
        let kept = std::fs::read_to_string(dir.0.join("connections.json")).unwrap();
        assert!(!kept.contains("a1"), "the sign-in is a secret: {kept}");
        let (again, why) = ask(at, Method::POST, "/api/connections", &pc, Some(new)).await;
        assert_eq!(
            (again, &why["error"]),
            (
                StatusCode::BAD_REQUEST,
                &json!("Job Shop is connected already.")
            )
        );

        // The first token is turned down by now, so it's renewed.
        let ran = server
            .connections
            .run(&call("get-job", false))
            .await
            .unwrap();
        assert_eq!(ran.text, "\"get-job\" ran");

        // What one device sets holds for the assistant on all.
        let asks = || {
            let apps = server.connections.apps();
            let tools = apps
                .first()
                .map(|a| a.tools.iter().map(|t| (t.name.clone(), t.asks)).collect());
            tools.unwrap_or_else(Vec::new)
        };
        assert_eq!(
            asks(),
            [("get-job".into(), false), ("set-due-date".into(), true)]
        );
        let path = format!("/api/connections/{}", one["id"]);
        let set = async |change: Value| ask(at, Method::PUT, &path, &pc, Some(change)).await;
        let allowed = json!({"tool": {"name": "set-due-date", "rule": "allow"}, "lookups": "ask"});
        let (_, after) = set(allowed).await;
        assert_eq!(after["list"][1]["rule"], "allow");
        assert_eq!(
            asks(),
            [("get-job".into(), true), ("set-due-date".into(), false)]
        );
        set(json!({"tool": {"name": "set-due-date", "rule": null}, "changes": "off"})).await;
        assert_eq!(asks(), [("get-job".into(), true)]);
        let off = server.connections.run(&call("set-due-date", true)).await;
        assert!(off.is_err());
        assert_eq!(
            set(json!({"changes": "allow"})).await.0,
            StatusCode::BAD_REQUEST
        );
        set(json!({"name": " The  shop "})).await;
        assert_eq!(server.connections.names(), ["The shop"]);

        ask(at, Method::DELETE, &path, &phone, None).await;
        assert_eq!(list(&pc).await, json!([]));
        let id = one["id"].as_u64().unwrap();
        assert!(
            !std::fs::read_to_string(dir.0.join("secrets.json"))
                .unwrap()
                .contains(&format!("mcp:{id}"))
        );
        assert!(!dir.0.join(format!("connections/{id}.json")).exists());
    }

    #[tokio::test]
    async fn an_app_can_be_connected_with_a_key() {
        let dir = TestDir::new("connection-key");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let phone = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let shop = shop().await;
        let add_at = async |path: &str, key: &str| {
            let new = json!({"url": format!("http://{shop}{path}"), "key": key});
            ask(at, Method::POST, "/api/connections", &phone, Some(new)).await
        };
        let add = async |key: &str| add_at("/mcp", key).await;
        let (_, why) = add_at("/elsewhere", "the key").await;
        let why = why["error"].as_str().unwrap().to_owned();
        assert!(
            why.starts_with("There's no MCP server at that address."),
            "{why}"
        );
        let (status, why) = add("wrong").await;
        assert_eq!(
            (status, &why["error"]),
            (
                StatusCode::BAD_REQUEST,
                &json!("The app didn't take that key.")
            )
        );
        assert!(server.connections.names().is_empty());
        let (_, added) = add(" pasted ").await;
        assert_eq!(added, json!({"id": 1}));
        // A computer's assistant asks for the tools, and has them run here.
        let (_, apps) = ask(at, Method::GET, "/api/apps", &phone, None).await;
        let tool = &apps[0]["tools"][1];
        assert_eq!(
            (&apps[0]["name"], &tool["name"], &tool["asks"]),
            (&json!("Job Shop"), &json!("set-due-date"), &json!(true))
        );
        let run = async |approved: bool| {
            let call = json!(call("set-due-date", approved));
            ask(at, Method::POST, "/api/apps/run", &phone, Some(call)).await
        };
        let (status, why) = run(false).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");
        assert!(why["error"].as_str().unwrap().contains("approve"), "{why}");
        assert_eq!(run(true).await.1["text"], "\"set-due-date\" ran");
        let bad = json!({"url": "http://example.com/mcp"});
        let (status, _) = ask(at, Method::POST, "/api/connections", &phone, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// An AI provider with OpenAI's API on a free port. Asked to mark mail
    /// done, it wants to; anything else gets two words, the second once
    /// `go` says so. Asked for a brief, it says the first email needs the
    /// user, the second is good to know, and the rest can wait.
    async fn provider(go: Arc<tokio::sync::Notify>) -> SocketAddr {
        let chat = async move |headers: HeaderMap, Json(asked): Json<Value>| {
            assert_eq!(headers["authorization"], "Bearer sk-secret");
            let last = asked["messages"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .clone();
            let text = last["content"].to_string();
            let delta = |delta: Value, end: Value| {
                let chunk = json!({"choices": [{"delta": delta, "finish_reason": end}]});
                format!("data: {chunk}\n\n")
            };
            if last["role"] == "tool" {
                assert!(asked["messages"].to_string().contains("(UTC+09:00)"));
                return delta(json!({"content": "Done!"}), json!("stop"));
            }
            if text.contains("Mark email ") {
                let id = text.split("Mark email ").nth(1).unwrap();
                let id: i64 = id.split(' ').next().unwrap().parse().unwrap();
                let arguments = json!({"ids": [id], "action": "done"}).to_string();
                let function = json!({"name": "update_emails", "arguments": arguments});
                let call = json!([{"index": 0, "id": "a", "function": function}]);
                return delta(json!({"tool_calls": call}), json!("tool_calls"));
            }
            go.notified().await;
            let ids: Vec<i64> = last["content"]
                .as_str()
                .unwrap_or_default()
                .split("<email id=\"")
                .skip(1)
                .map(|email| email.split_once('"').unwrap().0.parse().unwrap())
                .collect();
            if let [first, second, rest @ ..] = &ids[..] {
                let lines = [
                    json!({"gist": "One needs you."}),
                    json!({"needs": first, "text": "Asks about lunch"}),
                    json!({"know": second, "text": "Is back"}),
                    json!({"rest": rest, "text": "A sale"}),
                ];
                let lines = lines.map(|line| format!("{line}\n")).concat();
                return delta(json!({"content": lines}), json!("stop"));
            }
            delta(json!({"content": "Hello there"}), json!("stop"))
        };
        let models = async || Json(json!({"data": [{"id": "small"}, {"id": "big"}]}));
        let app = Router::new()
            .route("/v1/chat/completions", post(chat))
            .route("/v1/models", get(models));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        at
    }

    #[tokio::test]
    async fn a_phone_asks_the_assistant() {
        let dir = TestDir::new("assistant");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let ask = async |method, path: &str, body| ask(at, method, path, &credential, body).await;
        let account = add_account(&server);
        let incoming = spark_store::Incoming {
            account_id: account.id,
            mailbox: Some("INBOX".into()),
            uid: Some(1),
            message_id: Some("<1@x>".into()),
            from_address: "ana@example.com".into(),
            subject: "Lunch".into(),
            text: "At noon?".into(),
            date: 1,
            ..Default::default()
        };
        let email = {
            let mut store = server.engine.store();
            store.add_incoming(&incoming, false).unwrap();
            store.messages().unwrap()[0].id
        };

        let question = |chat: Option<&str>, text: &str| {
            Some(json!({"chat": chat, "text": text, "zone": "Asia/Tokyo"}))
        };
        let (status, why) = ask(Method::POST, "/api/chats", question(None, "Hi")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(why["error"].as_str().unwrap().contains("Anthropic API key"));

        let go = Arc::new(tokio::sync::Notify::new());
        let base = format!("http://{}/v1", provider(go.clone()).await);
        let set_up = json!({"preset": "custom", "baseUrl": base, "key": " sk-secret\n"});
        let (_, view) = ask(Method::PUT, "/api/ai", Some(set_up)).await;
        assert_eq!(view["keys"]["custom"], true);
        assert_eq!(view["missing"], "Choose a model in Settings → AI.");
        let (_, models) = ask(Method::GET, "/api/ai/models", None).await;
        assert_eq!(models, json!(["big", "small"]));
        // The key stays, unsaid.
        let model = json!({"preset": "custom", "baseUrl": base, "model": "big"});
        let (_, view) = ask(Method::PUT, "/api/ai", Some(model)).await;
        assert_eq!(view["missing"], Value::Null);
        assert!(!view.to_string().contains("sk-secret"));

        let (status, asked) = ask(Method::POST, "/api/chats", question(None, "Hi")).await;
        assert_eq!(status, StatusCode::OK, "{asked}");
        let chat = asked["id"].as_str().unwrap();
        let path = format!("/api/chats/{chat}");
        // Asked again meanwhile, it's still at the first.
        let (status, busy) = ask(Method::POST, "/api/chats", question(Some(chat), "Hi")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(busy["error"].as_str().unwrap().contains("still answering"));
        // Left with the answer on its way, and back again.
        let (status, _) = ask(Method::POST, &format!("{path}/away"), None).await;
        assert_eq!(status, StatusCode::OK);
        // The answer, once it's done or asks for something, and the lines it came in.
        let answer = async || {
            let mut request = Client::new()
                .get(format!("http://{at}{path}/live"))
                .bearer_auth(&credential)
                .send()
                .await
                .unwrap();
            let (mut lines, mut text) = (0, String::new());
            loop {
                let chunk = request.chunk().await.unwrap().expect("ends once it's done");
                text.push_str(std::str::from_utf8(&chunk).unwrap());
                while let Some((line, rest)) = text.split_once('\n') {
                    let now: Value = serde_json::from_str(line).unwrap();
                    text = rest.to_owned();
                    lines += 1;
                    // The provider goes on once the phone looks.
                    go.notify_one();
                    if now["text"].is_string() {
                        continue;
                    }
                    let card = &now["answer"]["blocks"][0]["card"];
                    if now["answer"]["status"] != "working" || card["state"] == "waiting" {
                        return (now, lines);
                    }
                }
            }
        };
        let (first, lines) = answer().await;
        assert!(lines > 1, "shown from before it was there");
        assert_eq!(first["entries"], 2);
        assert_eq!(first["answer"]["blocks"][0]["text"], "Hello there");

        let mark = format!("Mark email {email} done");
        ask(Method::POST, "/api/chats", question(Some(chat), &mark)).await;
        let (asks, _) = answer().await;
        let state = || server.engine.store().message(email).unwrap().unwrap().state;
        assert_eq!(state(), spark_store::MessageState::Inbox);
        let card = &asks["answer"]["blocks"][0]["card"]["id"];
        let yes = json!({"card": card, "approve": true});
        let (status, _) = ask(Method::POST, &format!("{path}/card"), Some(yes)).await;
        assert_eq!(status, StatusCode::OK);
        while server.ai.assistant.latest(chat).unwrap().1.status == Status::Working {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(state(), spark_store::MessageState::Done);

        let (_, whole) = ask(Method::GET, &path, None).await;
        assert_eq!(whole["entries"].as_array().unwrap().len(), 4);
        assert_eq!(whole["entries"][3]["answer"]["blocks"][1]["text"], "Done!");
        let (_, chats) = ask(Method::GET, "/api/chats", None).await;
        assert_eq!(chats[0]["title"], "Hi");
        ask(Method::DELETE, &path, None).await;
        let (status, _) = ask(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // No file of the server's.
        let file = json!({"text": "Hi", "files": [{"kind": "file", "path": "/etc/passwd"}]});
        let (status, _) = ask(Method::POST, "/api/chats", Some(file)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let file = json!({"kind": "upload", "path": "../secrets.json", "name": "a"});
        let file = json!({"text": "Hi", "files": [file]});
        let (_, gone) = ask(Method::POST, "/api/chats", Some(file)).await;
        assert!(gone["error"].as_str().unwrap().contains("no longer here"));
    }

    #[tokio::test]
    async fn a_phone_is_caught_up_and_helped_to_write() {
        let dir = TestDir::new("brief");
        let (server, at) = start(&dir).await;
        let code = server.devices.new_code(now_ms()).unwrap();
        let credential = server.devices.pair(&code, "Phone", now_ms()).unwrap();
        let ask = async |method, path: &str, body| ask(at, method, path, &credential, body).await;
        let account = add_account(&server);
        let arrives = |uid: u32, from: &str, answers: Option<u32>| {
            let incoming = spark_store::Incoming {
                account_id: account.id,
                mailbox: Some("INBOX".into()),
                uid: Some(uid),
                message_id: Some(format!("<{uid}@x>")),
                in_reply_to: answers.map(|to| format!("<{to}@x>")),
                from_address: from.into(),
                subject: format!("Email {}", answers.unwrap_or(uid)),
                text: "At noon?".into(),
                unread: from != "me@example.com",
                date: uid.into(),
                ..Default::default()
            };
            let mut store = server.engine.store();
            store.add_incoming(&incoming, false).unwrap();
        };
        // The newest comes first.
        arrives(3, "ana@example.com", None);
        arrives(2, "bo@example.com", None);
        arrives(1, "shop@example.com", None);
        let brief = async || ask(Method::GET, "/api/inbox", None).await.1["brief"].clone();
        assert_eq!(brief().await, Value::Null, "there's no AI to ask");
        let wanted = || Some(json!({"zone": "Asia/Tokyo"}));
        let (status, _) = ask(Method::POST, "/api/brief", wanted()).await;
        assert_eq!(status, StatusCode::CONFLICT);

        let go = Arc::new(tokio::sync::Notify::new());
        let base = format!("http://{}/v1", provider(go.clone()).await);
        let set_up =
            json!({"preset": "custom", "baseUrl": base, "model": "big", "key": "sk-secret"});
        ask(Method::PUT, "/api/ai", Some(set_up)).await;
        assert_eq!(brief().await, json!({"fresh": 3, "kept": null}));

        ask(Method::POST, "/api/brief", wanted()).await;
        let now = brief().await;
        assert_eq!(
            (&now["fresh"], &now["kept"]["about"]),
            (&json!(0), &json!(3))
        );
        assert_eq!(now["kept"]["state"], "writing");
        let lines = async |path: &str, body: Option<Value>| {
            let url = format!("http://{at}{path}");
            let request = match body {
                Some(body) => Client::new()
                    .post(url)
                    .header("Origin", format!("https://{at}"))
                    .header("Content-Type", "application/json")
                    .body(body.to_string()),
                None => Client::new().get(url),
            };
            let answer = request.bearer_auth(&credential).send().await.unwrap();
            let text = answer.text().await.unwrap();
            let lines = text.lines().filter(|line| !line.is_empty());
            let lines = lines.map(|line| serde_json::from_str(line).unwrap());
            lines.collect::<Vec<Value>>()
        };
        let (said, ()) = tokio::join!(lines("/api/brief/live", None), async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            go.notify_one();
        });
        assert_eq!(said[0]["state"], "writing");
        let done = said.last().unwrap();
        assert_eq!(
            (&done["state"], &done["missed"]),
            (&json!("done"), &json!(0))
        );
        assert_eq!(done["gist"], "One needs you.");
        assert_eq!(done["items"][0]["address"], "ana@example.com");
        assert_eq!(done["items"][0]["needs"], true);
        assert_eq!(done["items"][1]["text"], "Is back");
        assert_eq!(done["rest"]["rows"][0]["subject"], "Email 1");

        // What the user sees to leaves it, however they do.
        let bo = done["items"][1]["id"].clone();
        let change = json!({"ids": [bo], "change": "done"});
        let (_, was) = ask(Method::POST, "/api/mail", Some(change)).await;
        arrives(4, "me@example.com", Some(3));
        let kept = brief().await["kept"].clone();
        assert_eq!((&kept["items"], &kept["handled"]), (&json!([]), &json!(2)));
        ask(Method::POST, "/api/undo", Some(was["was"].clone())).await;
        assert_eq!(brief().await["kept"]["items"][0]["id"], bo);

        arrives(5, "ana@example.com", Some(3));
        assert_eq!(brief().await["fresh"], 1);
        ask(Method::DELETE, "/api/brief", None).await;
        assert_eq!(brief().await, json!({"fresh": 0, "kept": null}));
        assert!(lines("/api/brief/live", None).await.is_empty());

        go.notify_one();
        let shorter = json!({
            "action": {"type": "rewrite", "text": "Hello over there", "how": "shorten"},
            "account": account.id,
        });
        let written = lines("/api/ai/write", Some(shorter)).await;
        assert_eq!(written[0]["data"]["text"], "Hello there");
        assert_eq!(written[1]["event"], "done");
        let (status, _) = ask(
            Method::POST,
            "/api/ai/write",
            Some(json!({"action": {"type": "write", "instructions": " "}, "account": 1})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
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
