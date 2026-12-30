//! Asks an app for its tools and runs them. The protocol has two eras: since
//! 2026-07-28 each request stands on its own, and before that a session
//! began with a handshake. Which one an app speaks shows as it's first asked.

use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::StreamExt;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, WWW_AUTHENTICATE};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use spark_ai::sse::Parser;
use tokio::sync::Mutex;
use url::Url;

use crate::{Challenge, Error, MAX_ANSWER, Result, http, line};

/// The version where each request stands on its own.
const MODERN: &str = "2026-07-28";
/// The ones that begin with a handshake, newest first.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// MCP's own errors, which only an app of the modern era answers.
const MODERN_ERRORS: std::ops::RangeInclusive<i64> = -32099..=-32020;
/// It doesn't speak the version it was asked in.
const UNSUPPORTED_VERSION: i64 = -32022;

/// Pages of tools read, and tools kept.
const MAX_PAGES: usize = 50;
const MAX_TOOLS: usize = 1000;

/// What an app says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The name it wants shown.
    pub title: Option<String>,
    /// How to use it, for the model.
    pub instructions: String,
}

/// A tool of an app's, as the app describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
    /// Whether it only looks, if the app says.
    #[serde(default)]
    pub read_only: Option<bool>,
}

/// What a tool returned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Called {
    pub text: String,
    pub pictures: Vec<Picture>,
    /// The tool itself says it didn't work.
    pub is_error: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub mime: String,
    /// Base64.
    pub data: String,
}

#[derive(Clone, Debug)]
enum Link {
    Modern,
    Legacy {
        version: String,
        session: Option<String>,
    },
}

/// An app.
pub struct Client {
    http: reqwest::Client,
    url: Url,
    /// How it's spoken to, once that's known.
    link: Mutex<Option<Link>>,
    next: AtomicU64,
}

impl Client {
    pub fn new(url: Url) -> Self {
        Self {
            http: http(),
            url,
            link: Mutex::default(),
            next: AtomicU64::new(1),
        }
    }

    /// Finds out how to speak to the app, and who it is. `token` is what the
    /// user's sign-in gave, if they signed in.
    pub async fn connect(&self, token: Option<&str>) -> Result<About> {
        let mut link = self.link.lock().await;
        let (found, about) = self.find_out(token).await?;
        *link = Some(found);
        Ok(about)
    }

    async fn find_out(&self, token: Option<&str>) -> Result<(Link, About)> {
        let asked = self
            .send(token, &Link::Modern, "server/discover", json!({}), &[])
            .await;
        let refused = match asked {
            Ok((said, _)) if speaks(&said["supportedVersions"], MODERN) => {
                let info = &said["_meta"]["io.modelcontextprotocol/serverInfo"];
                return Ok((Link::Modern, about(info, &said)));
            }
            Err(e @ (Error::SignIn(_) | Error::Network(_) | Error::Http { status: 429, .. })) => {
                return Err(e);
            }
            Ok(_) => None,
            Err(e) => Some(e),
        };
        let hello = json!({
            "protocolVersion": LEGACY[0],
            "capabilities": {},
            "clientInfo": client_info(),
        });
        let start = Link::Legacy {
            version: LEGACY[0].into(),
            session: None,
        };
        let (said, session) = match self.send(token, &start, "initialize", hello, &[]).await {
            Ok(said) => said,
            // What it said first, in the terms it knows.
            Err(e) => match refused {
                Some(Error::Rpc { code, message }) if MODERN_ERRORS.contains(&code) => {
                    return Err(Error::Rpc { code, message });
                }
                _ => return Err(e),
            },
        };
        let version = said["protocolVersion"].as_str().unwrap_or_default();
        if !LEGACY.contains(&version) {
            return Err(Error::Other(
                "It speaks a version of MCP that spark-rs doesn't know.".into(),
            ));
        }
        let link = Link::Legacy {
            version: version.to_owned(),
            session,
        };
        self.notify(token, &link, "notifications/initialized")
            .await?;
        Ok((link, about(&said["serverInfo"], &said)))
    }

    /// Every tool the app has.
    pub async fn tools(&self, token: Option<&str>) -> Result<Vec<ToolInfo>> {
        let mut tools: Vec<ToolInfo> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.ask(token, "tools/list", params, &[]).await?;
            for tool in page["tools"].as_array().into_iter().flatten() {
                if let Some(tool) = read_tool(tool)
                    && tools.len() < MAX_TOOLS
                    && !tools.iter().any(|t| t.name == tool.name)
                {
                    tools.push(tool);
                }
            }
            // An empty one is one too.
            let next = page["nextCursor"].as_str().map(str::to_owned);
            if next.is_none() || next == cursor || tools.len() == MAX_TOOLS {
                break;
            }
            cursor = next;
        }
        Ok(tools)
    }

    /// Runs `tool`.
    pub async fn call(
        &self,
        token: Option<&str>,
        tool: &ToolInfo,
        input: &Value,
    ) -> Result<Called> {
        let params = json!({ "name": tool.name, "arguments": input });
        let mut headers = vec![("Mcp-Name".to_owned(), header_value(&tool.name))];
        for (name, path) in param_headers(&tool.input_schema).unwrap_or_default() {
            let value = path.iter().fold(input, |value, key| &value[key.as_str()]);
            let value = match value {
                Value::String(text) => text.clone(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => continue,
            };
            headers.push((format!("Mcp-Param-{name}"), header_value(&value)));
        }
        let said = self.ask(token, "tools/call", params, &headers).await?;
        Ok(read_result(&said))
    }

    /// Asks something, saying hello first if need be, and again if the app
    /// has forgotten who we are.
    async fn ask(
        &self,
        token: Option<&str>,
        method: &str,
        params: Value,
        headers: &[(String, String)],
    ) -> Result<Value> {
        let known = self.link.lock().await.clone();
        let link = match known.clone() {
            Some(link) => link,
            None => self.relink(token).await?,
        };
        let sent = self.send(token, &link, method, params.clone(), headers);
        let forgotten = match sent.await {
            Ok((said, _)) => return Ok(said),
            Err(e) => {
                let session = matches!(
                    link,
                    Link::Legacy {
                        session: Some(_),
                        ..
                    }
                );
                let forgot = match &e {
                    // Neither has run anything.
                    Error::Http { status: 404, .. } | Error::Rpc { code: -32001, .. } => session,
                    Error::Rpc { code, .. } => *code == UNSUPPORTED_VERSION,
                    _ => false,
                };
                if !forgot || known.is_none() {
                    return Err(e);
                }
                self.relink(token).await?
            }
        };
        let (said, _) = self
            .send(token, &forgotten, method, params, headers)
            .await?;
        Ok(said)
    }

    async fn relink(&self, token: Option<&str>) -> Result<Link> {
        let mut link = self.link.lock().await;
        let (found, _) = self.find_out(token).await?;
        *link = Some(found.clone());
        Ok(found)
    }

    fn post(&self, token: Option<&str>, link: &Link, method: &str) -> RequestBuilder {
        let mut post = self
            .http
            .post(self.url.clone())
            .header(ACCEPT, "application/json, text/event-stream");
        if let Some(token) = token {
            post = post.bearer_auth(token);
        }
        match link {
            Link::Modern => post
                .header("MCP-Protocol-Version", MODERN)
                .header("Mcp-Method", method),
            // The handshake is what settles the version.
            Link::Legacy { .. } if method == "initialize" => post,
            Link::Legacy { version, session } => {
                let post = post.header("MCP-Protocol-Version", version);
                match session {
                    Some(session) => post.header("Mcp-Session-Id", session),
                    None => post,
                }
            }
        }
    }

    /// Sends a request. Returns its result, and the session it began, if any.
    async fn send(
        &self,
        token: Option<&str>,
        link: &Link,
        method: &str,
        mut params: Value,
        headers: &[(String, String)],
    ) -> Result<(Value, Option<String>)> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut post = self.post(token, link, method);
        if let Link::Modern = link {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": MODERN,
                "io.modelcontextprotocol/clientInfo": client_info(),
                "io.modelcontextprotocol/clientCapabilities": {},
            });
            for (name, value) in headers {
                post = post.header(name, value);
            }
        }
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let response = post.json(&body).send().await?;
        let status = response.status();
        if let Some(challenge) = challenge(status, response.headers()) {
            return Err(Error::SignIn(challenge));
        }
        let session = response
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let message = read_answer(response, id).await?;
        if let Some(error) = message.get("error").filter(|e| e.is_object()) {
            let said = error["message"].as_str().unwrap_or_default();
            return Err(Error::Rpc {
                code: error["code"].as_i64().unwrap_or_default(),
                message: match line(said, 500) {
                    said if said.is_empty() => "It said there was an error, not which.".into(),
                    said => said,
                },
            });
        }
        match message.get("result") {
            Some(result) if status.is_success() => Ok((result.clone(), session)),
            _ if status.is_success() => Err(Error::Other("It didn't answer in MCP.".into())),
            _ => Err(Error::Http {
                status: status.as_u16(),
                message: String::new(),
            }),
        }
    }

    async fn notify(&self, token: Option<&str>, link: &Link, method: &str) -> Result<()> {
        let body = json!({ "jsonrpc": "2.0", "method": method });
        let response = self.post(token, link, method).json(&body).send().await?;
        match challenge(response.status(), response.headers()) {
            Some(challenge) => Err(Error::SignIn(challenge)),
            None => Ok(()),
        }
    }
}

fn client_info() -> Value {
    json!({ "name": "spark-rs", "version": env!("CARGO_PKG_VERSION") })
}

fn speaks(versions: &Value, version: &str) -> bool {
    let mut versions = versions.as_array().into_iter().flatten();
    versions.any(|v| v == version)
}

fn about(info: &Value, said: &Value) -> About {
    let title = info["title"].as_str().map(|t| line(t, 40));
    About {
        title: title.filter(|t| !t.is_empty()),
        instructions: said["instructions"].as_str().unwrap_or_default().into(),
    }
}

/// The sign-in an answer asks for.
fn challenge(status: StatusCode, headers: &HeaderMap) -> Option<Challenge> {
    let values = headers.get_all(WWW_AUTHENTICATE).iter();
    let said: Vec<&str> = values.filter_map(|v| v.to_str().ok()).collect();
    let said = said.join(", ");
    let more = parameter(&said, "error").as_deref() == Some("insufficient_scope");
    let asks = status == StatusCode::UNAUTHORIZED || (status == StatusCode::FORBIDDEN && more);
    asks.then(|| Challenge {
        metadata: parameter(&said, "resource_metadata"),
        scopes: parameter(&said, "scope")
            .map(|s| s.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
    })
}

/// A parameter of a `WWW-Authenticate` header, quoted or not.
fn parameter(header: &str, name: &str) -> Option<String> {
    let mut rest = header;
    loop {
        // What's quoted isn't a name.
        let eq = rest.find('=')?;
        let before = rest[..eq].trim_end();
        let from = before
            .rfind(|c: char| c == ',' || c.is_whitespace())
            .map_or(0, |i| i + 1);
        let found = before[from..].eq_ignore_ascii_case(name);
        let after = rest[eq + 1..].trim_start();
        let (value, left) = match after.strip_prefix('"') {
            Some(quoted) => {
                let mut value = String::new();
                let mut chars = quoted.char_indices();
                let mut end = quoted.len();
                while let Some((i, c)) = chars.next() {
                    match c {
                        '"' => {
                            end = i + 1;
                            break;
                        }
                        '\\' => value.extend(chars.next().map(|(_, c)| c)),
                        c => value.push(c),
                    }
                }
                (value, &quoted[end..])
            }
            None => {
                let end = after
                    .find(|c: char| c == ',' || c.is_whitespace())
                    .unwrap_or(after.len());
                (after[..end].to_owned(), &after[end..])
            }
        };
        if found {
            return Some(value);
        }
        rest = left;
    }
}

/// The message that answers request `id`: the whole answer, or one of the
/// events in it.
async fn read_answer(response: Response, id: u64) -> Result<Value> {
    let status = response.status().as_u16();
    let kind = response.headers().get(CONTENT_TYPE);
    let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
    let events = kind.to_ascii_lowercase().starts_with("text/event-stream");
    let mut stream = response.bytes_stream();
    let mut size = 0;
    let mut all = Vec::new();
    let mut parser = Parser::default();
    while let Some(bytes) = stream.next().await {
        let bytes = bytes?;
        size += bytes.len();
        if size > MAX_ANSWER {
            return Err(Error::Other("Its answer was too big.".into()));
        }
        if !events {
            all.extend_from_slice(&bytes);
            continue;
        }
        for event in parser.push(&bytes) {
            // Others tell how far along it is.
            if let Ok(message) = serde_json::from_str::<Value>(&event.data)
                && message["id"] == id
                && message.get("method").is_none()
            {
                return Ok(message);
            }
        }
    }
    if events {
        return Err(Error::Network("the connection ended early".into()));
    }
    let said: Option<Value> = serde_json::from_slice(&all).ok();
    match said.filter(Value::is_object) {
        Some(message) if message.get("jsonrpc").is_some() => Ok(message),
        _ if status < 300 => Err(Error::Other(
            "There's no MCP server at that address.".into(),
        )),
        _ => Err(Error::Http {
            status,
            message: String::new(),
        }),
    }
}

fn read_tool(tool: &Value) -> Option<ToolInfo> {
    let name = tool["name"].as_str().filter(|n| !n.is_empty())?;
    let schema = &tool["inputSchema"];
    // MCP leaves out a tool whose headers can't be made.
    param_headers(schema)?;
    let hints = &tool["annotations"];
    let title = [&tool["title"], &hints["title"]];
    let title = title.iter().find_map(|t| t.as_str()).map(|t| line(t, 80));
    // One that destroys does more than look, whatever else it says.
    let read_only = match hints["destructiveHint"].as_bool() {
        Some(true) if hints["readOnlyHint"] != true => Some(false),
        _ => hints["readOnlyHint"].as_bool(),
    };
    Some(ToolInfo {
        name: name.to_owned(),
        title: title.filter(|t| !t.is_empty()),
        description: tool["description"].as_str().unwrap_or_default().into(),
        input_schema: if schema.is_object() {
            schema.clone()
        } else {
            json!({ "type": "object" })
        },
        read_only,
    })
}

/// The headers that repeat what's in a tool's input: each one's name, and
/// where in the input it is. `None` if the tool asks for ones there can't be.
fn param_headers(schema: &Value) -> Option<Vec<(String, Vec<String>)>> {
    const MARK: &str = "x-mcp-header";
    fn marks(schema: &Value) -> usize {
        match schema {
            Value::Object(all) => {
                usize::from(all.get(MARK).is_some_and(Value::is_string))
                    + all.values().map(marks).sum::<usize>()
            }
            Value::Array(all) => all.iter().map(marks).sum(),
            _ => 0,
        }
    }
    fn walk(
        schema: &Value,
        path: &mut Vec<String>,
        found: &mut Vec<(String, Vec<String>)>,
    ) -> bool {
        for (key, property) in schema["properties"].as_object().into_iter().flatten() {
            path.push(key.clone());
            if let Some(name) = property[MARK].as_str() {
                let token = !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
                let new = !found.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
                let kind = &property["type"];
                if !token || !new || !["string", "integer", "boolean"].iter().any(|k| kind == k) {
                    return false;
                }
                found.push((name.to_owned(), path.clone()));
            }
            if !walk(property, path, found) {
                return false;
            }
            path.pop();
        }
        true
    }
    let mut found = Vec::new();
    let ok = walk(schema, &mut Vec::new(), &mut found);
    // One somewhere else than in plain properties counts against it.
    (ok && found.len() == marks(schema)).then_some(found)
}

/// `value` as a header can have it.
fn header_value(value: &str) -> String {
    let plain = value.bytes().all(|b| (0x20..0x7f).contains(&b))
        && value.trim() == value
        && !(value.starts_with("=?base64?") && value.ends_with("?="));
    if plain {
        value.to_owned()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(value))
    }
}

fn read_result(said: &Value) -> Called {
    if said["resultType"] == "input_required" {
        return Called {
            text: "This tool asked for more from the user than spark-rs can give it. Nothing was done.".into(),
            is_error: true,
            ..Called::default()
        };
    }
    let mut texts: Vec<String> = Vec::new();
    let mut pictures = Vec::new();
    for part in said["content"].as_array().into_iter().flatten() {
        let text = |key: &str| part[key].as_str().unwrap_or_default().to_owned();
        match part["type"].as_str().unwrap_or_default() {
            "text" => texts.push(text("text")),
            "image" => pictures.push(Picture {
                mime: text("mimeType"),
                data: text("data"),
            }),
            "resource_link" => texts.push(format!("{}: {}", text("name"), text("uri"))),
            "resource" => match part["resource"]["text"].as_str() {
                Some(text) => texts.push(text.to_owned()),
                None => texts.push(format!(
                    "[A file it returned can't be read here: {}]",
                    part["resource"]["uri"].as_str().unwrap_or("no name")
                )),
            },
            kind => texts.push(format!(
                "[It returned something that can't be read here: {kind}]"
            )),
        }
    }
    let structured = &said["structuredContent"];
    if texts.is_empty() && !structured.is_null() {
        texts.push(structured.to_string());
    }
    Called {
        text: texts.join("\n\n"),
        pictures,
        is_error: said["isError"] == true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    use axum::response::IntoResponse;
    use axum::routing::post;
    use axum::{Json, Router};

    type Seen = Arc<StdMutex<Vec<(HeaderMap, Value)>>>;

    /// An app that answers each request with what `says` makes of it.
    async fn app<F>(says: F) -> (Client, Seen)
    where
        F: Fn(&HeaderMap, &Value) -> axum::response::Response + Clone + Send + Sync + 'static,
    {
        let seen = Seen::default();
        let kept = seen.clone();
        let answer = async move |headers: HeaderMap, Json(asked): Json<Value>| {
            kept.lock().unwrap().push((headers.clone(), asked.clone()));
            says(&headers, &asked)
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let routes = Router::new().route("/mcp", post(answer));
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        (Client::new(Url::parse(&url).unwrap()), seen)
    }

    fn result(asked: &Value, result: Value) -> axum::response::Response {
        Json(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result })).into_response()
    }

    fn error(asked: &Value, status: u16, code: i64) -> axum::response::Response {
        let error = json!({ "code": code, "message": "no" });
        let body = Json(json!({ "jsonrpc": "2.0", "id": asked["id"], "error": error }));
        (StatusCode::from_u16(status).unwrap(), body).into_response()
    }

    #[tokio::test]
    async fn a_modern_app_is_asked_without_a_handshake() {
        let (client, seen) = app(|_, asked| {
            match asked["method"].as_str().unwrap() {
                "server/discover" => result(asked, json!({
                    "resultType": "complete", "supportedVersions": [MODERN], "instructions": "Ask.",
                    "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "shop", "title": "Shop" } },
                })),
                "tools/list" if asked["params"]["cursor"].is_null() => result(asked, json!({
                    "nextCursor": "",
                    "tools": [
                        { "name": "get_job", "title": "Get job", "description": "One job.",
                          "annotations": { "readOnlyHint": true },
                          "inputSchema": { "type": "object", "properties": {
                              "site": { "type": "string", "x-mcp-header": "Site" }, "n": { "type": "integer" } } } },
                        { "name": "bad", "inputSchema": { "type": "object", "properties": {
                              "x": { "type": "number", "x-mcp-header": "X" } } } },
                    ],
                })),
                "tools/list" => result(asked, json!({ "tools": [
                    { "name": "wipe", "inputSchema": { "type": "object" }, "annotations": { "destructiveHint": true } },
                ] })),
                "tools/call" => result(asked, json!({ "content": [
                    { "type": "text", "text": "Laser" },
                    { "type": "image", "mimeType": "image/png", "data": "aGk=" },
                ] })),
                other => panic!("{other}"),
            }
        })
        .await;
        let about = client.connect(Some("t0k")).await.unwrap();
        assert_eq!(about.title.as_deref(), Some("Shop"));
        assert_eq!(about.instructions, "Ask.");
        let tools = client.tools(Some("t0k")).await.unwrap();
        let names: Vec<_> = tools
            .iter()
            .map(|t| (t.name.as_str(), t.read_only))
            .collect();
        assert_eq!(names, [("get_job", Some(true)), ("wipe", Some(false))]);

        let input = json!({ "site": "Zürich", "n": 4 });
        let called = client.call(Some("t0k"), &tools[0], &input).await.unwrap();
        assert_eq!((called.text.as_str(), called.is_error), ("Laser", false));
        assert_eq!(called.pictures[0].mime, "image/png");
        let seen = seen.lock().unwrap();
        let (headers, asked) = seen.last().unwrap();
        assert_eq!(headers["authorization"], "Bearer t0k");
        assert_eq!(headers["mcp-protocol-version"], MODERN);
        assert_eq!(headers["mcp-method"], "tools/call");
        assert_eq!(headers["mcp-name"], "get_job");
        assert_eq!(headers["mcp-param-site"], "=?base64?WsO8cmljaA==?=");
        assert_eq!(asked["params"]["arguments"], input);
        let version = &asked["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
        assert_eq!(version, MODERN);
    }

    #[tokio::test]
    async fn an_older_app_gets_its_handshake_and_a_new_one_when_it_forgets() {
        let sessions = Arc::new(AtomicU64::new(0));
        let (client, seen) = app(move |headers, asked| {
            let now = sessions.load(Ordering::Relaxed);
            match asked["method"].as_str().unwrap() {
                "server/discover" => error(asked, 400, -32600),
                "initialize" => {
                    let now = sessions.fetch_add(1, Ordering::Relaxed) + 1;
                    let said = json!({
                        "protocolVersion": "2025-06-18", "capabilities": {},
                        "serverInfo": { "name": "old-shop" },
                    });
                    ([("Mcp-Session-Id", format!("s{now}"))], result(asked, said)).into_response()
                }
                "notifications/initialized" => StatusCode::ACCEPTED.into_response(),
                "tools/call" => {
                    if now == 1 {
                        // It was restarted since.
                        return StatusCode::NOT_FOUND.into_response();
                    }
                    assert_eq!(headers["mcp-session-id"], "s2");
                    assert_eq!(headers["mcp-protocol-version"], "2025-06-18");
                    let progress = json!({ "jsonrpc": "2.0", "method": "notifications/progress" });
                    let said = json!({ "jsonrpc": "2.0", "id": asked["id"], "result": {
                        "content": [], "structuredContent": { "due": "Friday" }, "isError": true } });
                    let body = format!("event: message\ndata: {progress}\n\ndata: {said}\n\n");
                    ([(CONTENT_TYPE, "text/event-stream")], body).into_response()
                }
                other => panic!("{other}"),
            }
        })
        .await;
        assert_eq!(client.connect(None).await.unwrap(), About::default());
        let tool =
            read_tool(&json!({ "name": "due", "inputSchema": { "type": "object" } })).unwrap();
        let called = client.call(None, &tool, &json!({})).await.unwrap();
        assert_eq!(called.text, r#"{"due":"Friday"}"#);
        assert!(called.is_error);
        let seen = seen.lock().unwrap();
        let methods: Vec<_> = seen
            .iter()
            .map(|(_, a)| a["method"].as_str().unwrap())
            .collect();
        let hello = ["server/discover", "initialize", "notifications/initialized"];
        let all = [&hello[..], &["tools/call"], &hello[..], &["tools/call"]].concat();
        assert_eq!(methods, all);
    }

    #[tokio::test]
    async fn an_app_can_ask_for_a_sign_in_or_not_be_one() {
        let (client, _) = app(|_, _| {
            let said = r#"Bearer realm="a, scope=\"x\"", resource_metadata="https://a.example/meta", scope="jobs:read jobs:write""#;
            (StatusCode::UNAUTHORIZED, [(WWW_AUTHENTICATE, said)]).into_response()
        })
        .await;
        let Err(Error::SignIn(challenge)) = client.connect(None).await else {
            panic!("it wants a sign-in");
        };
        assert_eq!(
            challenge.metadata.as_deref(),
            Some("https://a.example/meta")
        );
        assert_eq!(challenge.scopes, ["jobs:read", "jobs:write"]);

        let (client, _) = app(|_, _| "<html>Hello</html>".into_response()).await;
        let e = client.connect(None).await.unwrap_err();
        assert_eq!(e.to_string(), "There's no MCP server at that address.");
        let (client, _) = app(|_, _| StatusCode::NOT_FOUND.into_response()).await;
        let e = client.connect(None).await.unwrap_err();
        assert_eq!(e.to_string(), "It answered 404.");
    }

    #[tokio::test]
    async fn a_call_that_fails_isnt_made_twice() {
        let (client, seen) = app(|_, asked| match asked["method"].as_str().unwrap() {
            "server/discover" => result(asked, json!({ "supportedVersions": [MODERN] })),
            _ => StatusCode::BAD_GATEWAY.into_response(),
        })
        .await;
        let tool = read_tool(&json!({ "name": "pay" })).unwrap();
        assert!(client.call(None, &tool, &json!({})).await.is_err());
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn headers_carry_any_text() {
        assert_eq!(header_value("us-west1"), "us-west1");
        assert_eq!(header_value(" padded "), "=?base64?IHBhZGRlZCA=?=");
        assert_eq!(header_value("line1\nline2"), "=?base64?bGluZTEKbGluZTI=?=");
        assert_eq!(
            header_value("=?base64?literal?="),
            "=?base64?PT9iYXNlNjQ/bGl0ZXJhbD89?="
        );
        let hidden = json!({ "type": "object", "properties": { "a": { "type": "array",
            "items": { "type": "string", "x-mcp-header": "A" } } } });
        assert_eq!(param_headers(&hidden), None);
    }
}
