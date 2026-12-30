//! The other apps the user connected for the AI Assistant, over MCP. They're
//! the server's, so one connected on any device is there on all of them:
//! it holds the sign-ins, encrypted, and asks the apps itself. The devices
//! only see what's connected and set what the assistant may do there.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use spark_assistant::{AppAnswer, AppCall, AppTool, ConnectedApp, readable};
use spark_mcp::oauth::{self, Pending, Refused, Returned, Tokens};
use spark_mcp::{Challenge, Client, Error, ToolInfo, check_address};
use spark_store::now_ms;
use url::{Host, Url};

use crate::files::{JsonFile, Secrets, private_dir};

/// How long a sign-in may take in the browser.
const SIGN_IN_LASTS: Duration = Duration::from_secs(15 * 60);
/// How old an app's list of tools gets before it's read again.
const TOOLS_LAST_MS: i64 = 6 * 60 * 60 * 1000;
const NAME_CHARS: usize = 40;
/// Of what a tool does, in the list of them.
const DOES_CHARS: usize = 200;
const NOT_THERE: &str =
    "There's no MCP server at that address. Copy it whole from the app's own settings or help.";
const GONE: &str = "That connection is no longer here.";

/// What the assistant may do with a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Rule {
    /// Run it without asking.
    Allow,
    /// Run it once the user approves.
    Ask,
    Off,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Connection {
    id: u32,
    name: String,
    /// The user chose the name, so the app's own doesn't replace it.
    named: bool,
    url: Url,
    /// For the tools that only look, and for those that change something.
    lookups: Rule,
    changes: Rule,
    /// For single tools, by name.
    #[serde(default)]
    tools: BTreeMap<String, Rule>,
    /// How to use it, in its own words.
    #[serde(default)]
    about: String,
    /// It wants the user to sign in (again).
    signed_out: bool,
    /// The scopes it has asked for.
    #[serde(default)]
    scopes: Vec<String>,
    /// When its tools were last read, Unix ms.
    #[serde(default)]
    read: i64,
    /// Why they couldn't be.
    #[serde(default)]
    problem: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// The last id given out: one is never given again.
    last: u32,
    connections: Vec<Connection>,
}

/// What the user is known by to an app.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Key {
    /// An API key or access token the user pasted.
    Pasted(String),
    SignedIn(Box<Tokens>),
}

struct Live {
    client: Client,
    /// Held while its sign-in is renewed: what renews it is good for once.
    renewing: tokio::sync::Mutex<()>,
}

struct Waiting {
    connection: u32,
    pending: Pending,
    until: Instant,
}

pub struct Connections {
    list: JsonFile,
    /// The folder with each one's tools.
    tools: PathBuf,
    secrets: Arc<Secrets>,
    live: Mutex<HashMap<u32, Arc<Live>>>,
    /// The sign-ins under way in a browser.
    waiting: Mutex<Vec<Waiting>>,
}

/// A connection to add.
#[derive(Deserialize)]
pub struct New {
    url: String,
    #[serde(default)]
    key: String,
}

/// What to change of a connection.
#[derive(Default, Deserialize)]
pub struct Change {
    name: Option<String>,
    lookups: Option<Rule>,
    changes: Option<Rule>,
    tool: Option<ToolChange>,
}

#[derive(Deserialize)]
struct ToolChange {
    name: String,
    /// Without one it's as the others of its kind.
    rule: Option<Rule>,
}

type Said<T> = Result<T, String>;

fn told(e: impl Into<anyhow::Error>) -> String {
    let e: anyhow::Error = e.into();
    eprintln!("spark-server: connections: {e:#}");
    format!("{e:#}")
}

fn key_name(id: u32) -> String {
    format!("mcp:{id}")
}

/// Whether a tool only looks. An app that doesn't say is taken by the tool's
/// name, and anything unclear as a change, which asks.
fn looks(tool: &ToolInfo) -> bool {
    const LOOKS: [&str; 10] = [
        "count", "describe", "fetch", "find", "get", "list", "lookup", "preview", "read", "search",
    ];
    const CHANGES: [&str; 12] = [
        "add", "approve", "cancel", "create", "delete", "edit", "move", "remove", "send", "set",
        "update", "write",
    ];
    if let Some(says) = tool.read_only {
        return says;
    }
    let words = readable(&tool.name).to_lowercase();
    let mut words = words.split(' ');
    let first = words.next().unwrap_or_default();
    // "get_or_create_job" does both.
    LOOKS.contains(&first) && (first == "preview" || !words.any(|w| CHANGES.contains(&w)))
}

impl Connection {
    fn rule(&self, tool: &ToolInfo) -> Rule {
        let kind = if looks(tool) {
            self.lookups
        } else {
            self.changes
        };
        self.tools.get(&tool.name).copied().unwrap_or(kind)
    }
}

fn title(tool: &ToolInfo) -> String {
    tool.title.clone().unwrap_or_else(|| readable(&tool.name))
}

/// `name` as a connection can have it: one line, not too long.
fn tidy(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c.is_control())
        .collect();
    let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
    let name: String = words.join(" ").chars().take(NAME_CHARS).collect();
    name.trim().to_owned()
}

/// `name`, with a number if another connection than `id` has it already.
fn own_name(name: &str, id: u32, all: &[Connection]) -> String {
    let taken = |name: &str| {
        let mut others = all.iter().filter(|c| c.id != id);
        others.any(|c| c.name.eq_ignore_ascii_case(name))
    };
    let mut own = name.to_owned();
    for number in 2.. {
        if !taken(&own) {
            break;
        }
        own = format!("{name} {number}");
    }
    own
}

/// What to call the app at `url` until it says: "Example" for mcp.example.com.
fn name_of(url: &Url) -> String {
    let Some(Host::Domain(host)) = url.host() else {
        return url.host_str().unwrap_or("App").to_owned();
    };
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    let name = match parts[..] {
        [.., name, short, _] if short.len() <= 3 && parts.len() > 3 => name,
        [.., name, _] => name,
        [name] => name,
        [] => "App",
    };
    tidy(&readable(name))
}

impl Connections {
    pub fn open(data: &Path, secrets: Arc<Secrets>) -> Self {
        Self {
            list: JsonFile::new(data.join("connections.json")),
            tools: data.join("connections"),
            secrets,
            live: Mutex::default(),
            waiting: Mutex::default(),
        }
    }

    fn all(&self) -> Said<Vec<Connection>> {
        let saved: Saved = self.list.read().map_err(told)?;
        Ok(saved.connections)
    }

    fn one(&self, id: u32) -> Said<Connection> {
        let found = self.all()?.into_iter().find(|c| c.id == id);
        found.ok_or_else(|| GONE.into())
    }

    fn update<T>(&self, id: u32, change: impl FnOnce(&mut Connection) -> T) -> Said<T> {
        let changed = self.list.update(|saved: &mut Saved| {
            let one = saved.connections.iter_mut().find(|c| c.id == id);
            one.map(change)
        });
        changed.map_err(told)?.ok_or_else(|| GONE.into())
    }

    fn tools_file(&self, id: u32) -> JsonFile {
        JsonFile::new(self.tools.join(format!("{id}.json")))
    }

    fn tools(&self, id: u32) -> Vec<ToolInfo> {
        self.tools_file(id).read().unwrap_or_default()
    }

    fn key(&self, id: u32) -> Said<Option<Key>> {
        let saved = self.secrets.get(&key_name(id)).map_err(told)?;
        let key = saved.map(|text| serde_json::from_str(&text)).transpose();
        key.map_err(|_| "Its saved sign-in can't be read. Sign in again.".into())
    }

    fn set_key(&self, id: u32, key: Option<&Key>) -> Said<()> {
        let text = match key {
            Some(key) => serde_json::to_string(key).map_err(told)?,
            None => String::new(),
        };
        self.secrets.set(&key_name(id), &text).map_err(told)
    }

    fn live(&self, connection: &Connection) -> Arc<Live> {
        let mut live = self.live.lock().unwrap();
        let new = || {
            Arc::new(Live {
                client: Client::new(connection.url.clone()),
                renewing: tokio::sync::Mutex::default(),
            })
        };
        live.entry(connection.id).or_insert_with(new).clone()
    }

    // ---- what the devices see ----

    fn summary(&self, c: &Connection) -> Value {
        let off = |t: &&ToolInfo| c.rule(t) != Rule::Off;
        let tools = self.tools(c.id);
        json!({
            "id": c.id, "name": c.name, "address": c.url.host_str(), "signedOut": c.signed_out,
            "problem": c.problem, "tools": tools.len(), "on": tools.iter().filter(off).count(),
        })
    }

    pub fn view(&self) -> Said<Value> {
        let all = self.all()?;
        Ok(all.iter().map(|c| self.summary(c)).collect())
    }

    /// The names of the ones there are.
    pub fn names(&self) -> Vec<String> {
        let all = self.all().unwrap_or_default();
        all.into_iter().map(|c| c.name).collect()
    }

    /// One of them, with its tools.
    pub fn view_one(&self, id: u32) -> Said<Value> {
        let c = self.one(id)?;
        let mut view = self.summary(&c);
        view["lookups"] = json!(c.lookups);
        view["changes"] = json!(c.changes);
        view["pasted"] = json!(matches!(self.key(id), Ok(Some(Key::Pasted(_)))));
        let tools = self.tools(id);
        let list = tools.iter().map(|tool| {
            let does: String = tool.description.chars().take(DOES_CHARS).collect();
            json!({
                "name": tool.name, "title": title(tool), "does": does, "looks": looks(tool),
                "rule": c.tools.get(&tool.name),
            })
        });
        view["list"] = list.collect();
        Ok(view)
    }

    pub fn change(&self, id: u32, change: Change) -> Said<()> {
        // It would run whatever the app adds later.
        if change.changes == Some(Rule::Allow) {
            return Err("Changes can go ahead without asking only tool by tool.".into());
        }
        let name = change.name.as_deref().map(tidy);
        if name.as_deref() == Some("") {
            return Err("Give it a name.".into());
        }
        let changed = self.list.update(|saved: &mut Saved| {
            let name = name.map(|name| own_name(&name, id, &saved.connections));
            let one = saved.connections.iter_mut().find(|c| c.id == id)?;
            if let Some(name) = name {
                (one.name, one.named) = (name, true);
            }
            one.lookups = change.lookups.unwrap_or(one.lookups);
            one.changes = change.changes.unwrap_or(one.changes);
            match change.tool {
                Some(ToolChange {
                    name,
                    rule: Some(rule),
                }) => _ = one.tools.insert(name, rule),
                Some(ToolChange { name, rule: None }) => _ = one.tools.remove(&name),
                None => {}
            }
            Some(())
        });
        changed.map_err(told)?.ok_or_else(|| GONE.into())
    }

    // ---- connecting ----

    /// Connects an app. If it wants the user to sign in, returns the page
    /// for that, which comes back to `redirect`.
    pub async fn add(self: &Arc<Self>, new: New, redirect: &str) -> Said<Value> {
        let url = check_address(&new.url)?;
        if let Some(there) = self.all()?.iter().find(|c| c.url == url) {
            return Err(format!("{} is connected already.", there.name));
        }
        let key = Some(new.key.trim()).filter(|k| !k.is_empty());
        let client = Client::new(url.clone());
        let (page, scopes) = match client.connect(key).await {
            Ok(_) => (None, Vec::new()),
            Err(Error::SignIn(_)) if key.is_some() => {
                return Err("The app didn't take that key.".into());
            }
            Err(Error::SignIn(challenge)) => {
                let begun = oauth::begin(&url, &challenge, redirect, None).await;
                (Some(begun.map_err(text)?), challenge.scopes)
            }
            Err(Error::Http {
                status: 404 | 405, ..
            }) => return Err(NOT_THERE.into()),
            Err(e) => return Err(text(e)),
        };
        let added = self.list.update(|saved: &mut Saved| {
            saved.last += 1;
            let id = saved.last;
            saved.connections.push(Connection {
                id,
                name: own_name(&name_of(&url), id, &saved.connections),
                named: false,
                url,
                lookups: Rule::Allow,
                changes: Rule::Ask,
                tools: BTreeMap::new(),
                about: String::new(),
                signed_out: page.is_some(),
                scopes,
                read: 0,
                problem: None,
            });
            id
        });
        let id = added.map_err(told)?;
        let Some((page, pending)) = page else {
            self.set_key(id, key.map(|k| Key::Pasted(k.to_owned())).as_ref())?;
            self.read_tools(id).await?;
            return Ok(json!({ "id": id }));
        };
        self.wait_for(id, pending);
        Ok(json!({ "id": id, "signIn": page }))
    }

    fn wait_for(&self, connection: u32, pending: Pending) {
        let mut waiting = self.waiting.lock().unwrap();
        waiting.retain(|w| w.until > Instant::now());
        waiting.push(Waiting {
            connection,
            pending,
            until: Instant::now() + SIGN_IN_LASTS,
        });
    }

    /// Signs in again: with a new `key`, or on the page it returns.
    pub async fn sign_in(self: &Arc<Self>, id: u32, key: &str, redirect: &str) -> Said<Value> {
        let connection = self.one(id)?;
        let key = key.trim();
        // One of its own, as this one may still be good.
        let client = Client::new(connection.url.clone());
        let asked = client.connect(Some(key).filter(|k| !k.is_empty())).await;
        let mut challenge = match asked {
            Ok(_) => {
                let pasted = (!key.is_empty()).then(|| Key::Pasted(key.to_owned()));
                self.set_key(id, pasted.as_ref())?;
                self.update(id, |c| c.signed_out = false)?;
                self.read_tools(id).await?;
                return Ok(json!({ "id": id }));
            }
            Err(Error::SignIn(_)) if !key.is_empty() => {
                return Err("The app didn't take that key.".into());
            }
            Err(Error::SignIn(challenge)) => challenge,
            Err(e) => return Err(text(e)),
        };
        if !challenge.scopes.is_empty() {
            join(&mut challenge.scopes, &connection.scopes);
        }
        let known = match self.key(id) {
            Ok(Some(Key::SignedIn(tokens))) => Some(tokens.client),
            _ => None,
        };
        let begun = oauth::begin(&connection.url, &challenge, redirect, known.as_ref()).await;
        let (page, pending) = begun.map_err(text)?;
        self.wait_for(id, pending);
        Ok(json!({ "id": id, "signIn": page }))
    }

    /// Ends a sign-in with what the browser came back with. Returns the
    /// app's name.
    pub async fn signed_in(self: &Arc<Self>, returned: Returned) -> Said<String> {
        let found = {
            let mut waiting = self.waiting.lock().unwrap();
            waiting.retain(|w| w.until > Instant::now());
            let state = returned.state.as_deref().unwrap_or_default();
            let at = waiting.iter().position(|w| w.pending.state == state);
            at.map(|at| waiting.swap_remove(at))
        };
        let Some(Waiting {
            connection: id,
            pending,
            ..
        }) = found
        else {
            return Err("This sign-in has ended. Start it again in spark-rs.".into());
        };
        let tokens = pending.finish(returned).await.map_err(text)?;
        let connection = self.one(id)?;
        {
            // A renewal under way would put the old one back.
            let live = self.live(&connection);
            let _only = live.renewing.lock().await;
            self.set_key(id, Some(&Key::SignedIn(Box::new(tokens))))?;
        }
        self.update(id, |c| c.signed_out = false)?;
        // What went wrong here shows with the connection.
        let _ = self.read_tools(id).await;
        Ok(self.one(id)?.name)
    }

    pub async fn remove(&self, id: u32) -> Said<()> {
        let key = self.key(id);
        let removed = self.list.update(|saved: &mut Saved| {
            let before = saved.connections.len();
            saved.connections.retain(|c| c.id != id);
            saved.connections.len() < before
        });
        if !removed.map_err(told)? {
            return Err(GONE.into());
        }
        self.live.lock().unwrap().remove(&id);
        self.waiting.lock().unwrap().retain(|w| w.connection != id);
        self.set_key(id, None)?;
        for left in ["json", "lock"] {
            let _ = std::fs::remove_file(self.tools.join(format!("{id}.{left}")));
        }
        if let Ok(Some(Key::SignedIn(tokens))) = key {
            tokio::spawn(async move { tokens.revoke().await });
        }
        Ok(())
    }

    // ---- asking them ----

    /// The token to ask with, renewed if it has ended, or if the app
    /// `refused` it.
    async fn token(self: &Arc<Self>, id: u32, refused: Option<&str>) -> Said<Option<String>> {
        let (this, refused) = (self.clone(), refused.map(str::to_owned));
        // Of its own: a Stop mustn't lose what a renewal gave.
        let renewal = tokio::spawn(async move { this.renewed(id, refused.as_deref()).await });
        renewal.await.map_err(told)?
    }

    async fn renewed(&self, id: u32, refused: Option<&str>) -> Said<Option<String>> {
        let connection = self.one(id)?;
        let live = self.live(&connection);
        let _only = live.renewing.lock().await;
        let mut tokens = match self.key(id)? {
            None => return Ok(None),
            Some(Key::Pasted(key)) => return Ok(Some(key)),
            Some(Key::SignedIn(tokens)) => tokens,
        };
        if tokens.ended() || refused == Some(tokens.access.as_str()) {
            match tokens.renew().await {
                Ok(()) => self.set_key(id, Some(&Key::SignedIn(tokens.clone())))?,
                Err(Refused::Over) => return Err(self.signed_out(&connection, &[])),
                Err(Refused::Failed(e)) => return Err(text(e)),
            }
        }
        Ok(Some(tokens.access))
    }

    /// Notes that the app wants the user to sign in, and says so.
    fn signed_out(&self, connection: &Connection, scopes: &[String]) -> String {
        let _ = self.update(connection.id, |c| {
            c.signed_out = true;
            join(&mut c.scopes, scopes);
        });
        format!(
            "{} wants the user to sign in again: Settings → Connections.",
            connection.name
        )
    }

    /// Asks an app something with the user's sign-in.
    async fn ask<T, F>(
        self: &Arc<Self>,
        connection: &Connection,
        ask: impl Fn(Arc<Live>, Option<String>) -> F,
    ) -> Said<Result<T, Error>>
    where
        F: Future<Output = spark_mcp::Result<T>>,
    {
        let id = connection.id;
        let live = self.live(connection);
        let token = self.token(id, None).await?;
        let mut said = ask(live.clone(), token.clone()).await;
        if let (Err(Error::SignIn(_)), Some(old)) = (&said, &token) {
            // It ended sooner than it said. Nothing was done yet.
            let new = self.token(id, Some(old)).await?;
            if new != token {
                said = ask(live, new).await;
            }
        }
        match said {
            Err(Error::SignIn(Challenge { scopes, .. })) => {
                Err(self.signed_out(connection, &scopes))
            }
            said => {
                if said.is_ok() && connection.signed_out {
                    self.update(id, |c| c.signed_out = false)?;
                }
                Ok(said)
            }
        }
    }

    /// Reads what an app can do now.
    pub async fn read_tools(self: &Arc<Self>, id: u32) -> Said<()> {
        let connection = self.one(id)?;
        let asked = |live: Arc<Live>, token: Option<String>| async move {
            let about = live.client.connect(token.as_deref()).await?;
            Ok((about, live.client.tools(token.as_deref()).await?))
        };
        let read = match self.ask(&connection, asked).await {
            Ok(Ok(read)) => Ok(read),
            Ok(Err(e)) => Err(text(e)),
            Err(e) => Err(e),
        };
        let (about, tools) = match read {
            Ok(read) => read,
            Err(e) => {
                self.update(id, |c| c.problem = Some(e.clone()))?;
                return Err(e);
            }
        };
        private_dir(&self.tools).map_err(told)?;
        let write = self
            .tools_file(id)
            .update(|saved: &mut Vec<ToolInfo>| *saved = tools);
        write.map_err(told)?;
        let title = about.title.as_deref().map(tidy).filter(|t| !t.is_empty());
        let updated = self.list.update(|saved: &mut Saved| {
            let title = title.map(|title| own_name(&title, id, &saved.connections));
            let one = saved.connections.iter_mut().find(|c| c.id == id)?;
            if let Some(title) = title
                && !one.named
            {
                one.name = title;
            }
            one.about = about.instructions;
            one.read = now_ms();
            one.problem = None;
            Some(())
        });
        updated.map_err(told)?.ok_or_else(|| GONE.into())
    }

    /// Reads again what the apps can do, where that's old.
    pub fn keep_read(self: &Arc<Self>) {
        for connection in self.all().unwrap_or_default() {
            if !connection.signed_out && now_ms() - connection.read > TOOLS_LAST_MS {
                let this = self.clone();
                tokio::spawn(async move { this.read_tools(connection.id).await });
            }
        }
    }

    /// The apps as the assistant has them.
    pub fn apps(&self) -> Vec<ConnectedApp> {
        let all = self.all().unwrap_or_default();
        let apps = all.into_iter().map(|c| {
            let tools = self.tools(c.id);
            let on = tools.into_iter().filter(|tool| c.rule(tool) != Rule::Off);
            let tools = on.map(|tool| AppTool {
                title: title(&tool),
                asks: c.rule(&tool) == Rule::Ask,
                name: tool.name,
                description: tool.description,
                input_schema: tool.input_schema,
            });
            ConnectedApp {
                tools: tools.collect(),
                name: c.name,
                about: c.about,
            }
        });
        apps.filter(|app| !app.tools.is_empty()).collect()
    }

    /// Runs a tool of an app's for the assistant.
    pub async fn run(self: &Arc<Self>, call: &AppCall) -> Said<AppAnswer> {
        let AppCall {
            app, tool, input, ..
        } = call;
        let connection = self.all()?.into_iter().find(|c| c.name == *app);
        let connection = connection.ok_or_else(|| format!("{app} isn't connected anymore."))?;
        let tools = self.tools(connection.id);
        let tool = tools.into_iter().find(|t| t.name == *tool);
        let tool = tool.filter(|t| connection.rule(t) != Rule::Off);
        let tool = tool.ok_or_else(|| format!("{app} doesn't have that tool anymore."))?;
        // The user may have changed that since it was asked for, on another device.
        if connection.rule(&tool) == Rule::Ask && !call.approved {
            return Err(
                "The user wants to approve this now. Ask them to repeat the question.".into(),
            );
        }
        let asked = |live: Arc<Live>, token: Option<String>| {
            let (tool, input) = (tool.clone(), input.clone());
            async move { live.client.call(token.as_deref(), &tool, &input).await }
        };
        match self.ask(&connection, asked).await? {
            Ok(called) => Ok(AppAnswer {
                text: called.text,
                pictures: called
                    .pictures
                    .into_iter()
                    .map(|p| spark_assistant::Shown {
                        mime: p.mime,
                        data: p.data,
                    })
                    .collect(),
                is_error: called.is_error,
            }),
            // The app's own words, which say what to do differently.
            Err(Error::Rpc { message, .. }) => Ok(AppAnswer {
                text: message,
                is_error: true,
                ..AppAnswer::default()
            }),
            Err(e) if looks(&tool) => Err(format!("{app}: {}", text(e))),
            Err(e) => Err(format!(
                "{app}: {} It may have gone through all the same: look before trying again.",
                text(e)
            )),
        }
    }
}

fn text(e: Error) -> String {
    match e {
        Error::Other(why) => why,
        e => e.to_string(),
    }
}

/// Adds the `more` that aren't there yet.
fn join(all: &mut Vec<String>, more: &[String]) {
    for one in more {
        if !all.contains(one) {
            all.push(one.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_isnt_clearly_a_lookup_asks() {
        let tool = |name: &str, read_only| ToolInfo {
            name: name.into(),
            title: None,
            description: String::new(),
            input_schema: json!({}),
            read_only,
        };
        for name in [
            "get-job",
            "searchJobs",
            "list_invoices",
            "preview-job-status-change",
            "describe-permissions",
        ] {
            assert!(looks(&tool(name, None)), "{name}");
        }
        for name in [
            "update-job",
            "get_or_create_job",
            "run-scheduler",
            "getter",
            "",
            "execute_sql",
        ] {
            assert!(!looks(&tool(name, None)), "{name}");
        }
        assert!(looks(&tool("run-report", Some(true))));
        assert!(!looks(&tool("get-job", Some(false))));
    }

    #[test]
    fn an_app_gets_a_name_of_its_own() {
        let name = |url: &str| name_of(&Url::parse(url).unwrap());
        assert_eq!(name("https://acme.fulcrumpro.com/api/mcp"), "Fulcrumpro");
        assert_eq!(name("https://mcp.shop.co.uk/"), "Shop");
        assert_eq!(name("http://localhost:3000/mcp"), "Localhost");
        assert_eq!(name("http://127.0.0.1:3000/mcp"), "127.0.0.1");
        assert_eq!(tidy("  Job\n Shop\u{0} "), "Job Shop");
    }
}
