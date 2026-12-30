//! Signing in to an app, in the user's browser: finding who signs users in,
//! registering spark-rs there, and the tokens that come of it (OAuth 2.1, as
//! MCP asks for it).

use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use reqwest::Response;
use reqwest::header::ACCEPT;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use url::form_urlencoded::byte_serialize;

use crate::reach::may_open;
use crate::{Challenge, Error, Result, http, line};

/// The most of a sign-in's answer that's read.
const MAX_ANSWER: usize = 256 * 1024;
/// How long before a token ends it's renewed.
const EARLY_MS: i64 = 60_000;

/// spark-rs as an app's sign-in knows it. It counts there alone.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Registered {
    /// Who signs users in.
    issuer: String,
    /// Where the browser comes back to.
    redirect: String,
    id: String,
    secret: Option<String>,
    /// The secret goes in the request itself.
    in_body: bool,
}

/// What a sign-in gave.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub client: Registered,
    pub access: String,
    refresh: Option<String>,
    /// Unix ms.
    expires: Option<i64>,
    pub scopes: Vec<String>,
    resource: String,
    token_endpoint: Url,
    revocation_endpoint: Option<Url>,
}

/// A sign-in under way in the browser.
pub struct Pending {
    /// What the browser comes back with, so it's this one's answer.
    pub state: String,
    verifier: String,
    /// The issuer always says who it is.
    says_issuer: bool,
    client: Registered,
    scopes: Vec<String>,
    resource: String,
    token_endpoint: Url,
    revocation_endpoint: Option<Url>,
}

/// Why there are no new tokens.
#[derive(Debug)]
pub enum Refused {
    /// The user has to sign in again.
    Over,
    /// It may work later.
    Failed(Error),
}

fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as i64)
}

fn random(bytes: usize) -> String {
    let mut all = vec![0; bytes];
    getrandom::fill(&mut all).expect("the OS provides randomness");
    URL_SAFE_NO_PAD.encode(all)
}

fn other<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Other(why.into()))
}

/// `named`, if the app at `app` may have us go there.
fn open_to(named: &str, app: &Url) -> Result<Url> {
    match Url::parse(named) {
        Ok(url) if may_open(&url, app) => Ok(url),
        _ => other("Its sign-in is at an address spark-rs doesn't go to."),
    }
}

async fn read(response: Response) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(bytes) = stream.next().await {
        all.extend_from_slice(&bytes?);
        if all.len() > MAX_ANSWER {
            return other("Its sign-in answered with too much.");
        }
    }
    Ok(all)
}

/// A document about a sign-in, if there's one at `url`.
async fn document(http: &reqwest::Client, url: Url) -> Result<Option<Value>> {
    let response = http
        .get(url)
        .header(ACCEPT, "application/json")
        .send()
        .await?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let said = serde_json::from_slice(&read(response).await?).ok();
    Ok(said.filter(Value::is_object))
}

/// `base` with `name` at its well-known place, before its path or, `after`, behind it.
fn well_known(base: &Url, name: &str, after: bool) -> Url {
    let mut url = base.clone();
    let path = base.path().trim_end_matches('/');
    url.set_path(&if after {
        format!("{path}/.well-known/{name}")
    } else {
        format!("/.well-known/{name}{path}")
    });
    url.set_query(None);
    url
}

/// Whether `resource`, as the app names itself, is what's at `app`.
fn covers(resource: &str, app: &Url) -> bool {
    let Ok(url) = Url::parse(resource) else {
        return false;
    };
    let path = url.path().trim_end_matches('/');
    let rest = app.path().strip_prefix(path);
    url.origin() == app.origin() && rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
}

/// Who signs users in to the app at `app`, what the app calls itself there,
/// and the scopes it has.
async fn find_issuer(
    http: &reqwest::Client,
    app: &Url,
    challenge: &Challenge,
) -> Result<(String, String, Vec<String>)> {
    const NAME: &str = "oauth-protected-resource";
    let mut places = Vec::new();
    match &challenge.metadata {
        Some(named) => places.push(open_to(named, app)?),
        None => {
            places.push(well_known(app, NAME, false));
            let mut root = app.clone();
            root.set_path("");
            places.push(well_known(&root, NAME, false));
            places.dedup();
        }
    }
    for place in places {
        let Some(said) = document(http, place).await? else {
            continue;
        };
        let Some(issuer) = said["authorization_servers"][0].as_str() else {
            continue;
        };
        let resource = said["resource"].as_str().unwrap_or_default();
        if !covers(resource, app) {
            return other("Its sign-in is for another address than the one you gave.");
        }
        return Ok((
            issuer.into(),
            resource.into(),
            texts(&said["scopes_supported"]),
        ));
    }
    // Apps from before MCP said how sign users in themselves.
    let mut own = app.clone();
    own.set_query(None);
    Ok((app.origin().ascii_serialization(), own.into(), Vec::new()))
}

fn texts(list: &Value) -> Vec<String> {
    let all = list.as_array().into_iter().flatten();
    all.filter_map(|t| t.as_str().map(str::to_owned)).collect()
}

/// What `issuer` says of how it signs users in.
async fn find_endpoints(http: &reqwest::Client, issuer: &str, app: &Url) -> Result<Value> {
    let base = open_to(issuer, app)?;
    let mut places = vec![
        well_known(&base, "oauth-authorization-server", false),
        well_known(&base, "openid-configuration", false),
        well_known(&base, "openid-configuration", true),
    ];
    places.dedup();
    for place in places {
        if let Some(said) = document(http, place).await? {
            // Or it could pass for another.
            if said["issuer"] == issuer {
                return Ok(said);
            }
        }
    }
    other(
        "It wants a sign-in, but doesn't say how. If the app gives out access tokens or API keys, paste one instead.",
    )
}

/// Registers spark-rs with whoever signs users in to an app.
async fn register(
    http: &reqwest::Client,
    issuer: &Value,
    app: &Url,
    redirect: &str,
    scopes: &[String],
) -> Result<Registered> {
    let Some(place) = issuer["registration_endpoint"].as_str() else {
        return other(
            "It only signs in programs it knows already, and spark-rs isn't one. If the app gives out access tokens or API keys, paste one instead.",
        );
    };
    let place = open_to(place, app)?;
    let methods = texts(&issuer["token_endpoint_auth_methods_supported"]);
    let has = |m: &str| methods.iter().any(|had| had == m);
    let method = if has("none") {
        "none"
    } else if has("client_secret_post") {
        "client_secret_post"
    } else {
        // What it is when they don't say.
        "client_secret_basic"
    };
    let here = Url::parse(redirect).ok();
    let native = here.is_some_and(|u| matches!(u.host_str(), Some("localhost" | "127.0.0.1")));
    let mut asked = json!({
        "client_name": "spark-rs",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": method,
        "application_type": if native { "native" } else { "web" },
    });
    if !scopes.is_empty() {
        asked["scope"] = json!(scopes.join(" "));
    }
    let response = http.post(place).json(&asked).send().await?;
    let status = response.status();
    let said: Value = serde_json::from_slice(&read(response).await?).unwrap_or_default();
    let Some(id) = said["client_id"].as_str().filter(|_| status.is_success()) else {
        return other(format!(
            "Its sign-in didn't take spark-rs: {}",
            reason(&said, status.as_u16())
        ));
    };
    let secret = said["client_secret"].as_str().filter(|s| !s.is_empty());
    let given = said["token_endpoint_auth_method"]
        .as_str()
        .unwrap_or(method);
    Ok(Registered {
        issuer: issuer["issuer"].as_str().unwrap_or_default().into(),
        redirect: redirect.into(),
        id: id.into(),
        secret: secret.filter(|_| given != "none").map(str::to_owned),
        in_body: given == "client_secret_post",
    })
}

/// Why a sign-in turned something down, in its own words.
fn reason(said: &Value, status: u16) -> String {
    let text = |key: &str| {
        said[key]
            .as_str()
            .map(|t| line(t, 200))
            .filter(|t| !t.is_empty())
    };
    text("error_description")
        .or_else(|| text("error"))
        .unwrap_or_else(|| format!("it answered {status}"))
}

/// Starts a sign-in to the app at `app`, which answered `challenge`. Returns
/// the page for the user's browser, which comes back to `redirect`. `known`
/// is what an earlier sign-in was registered as.
pub async fn begin(
    app: &Url,
    challenge: &Challenge,
    redirect: &str,
    known: Option<&Registered>,
) -> Result<(Url, Pending)> {
    let http = http();
    let (issuer, resource, supported) = find_issuer(&http, app, challenge).await?;
    let says = find_endpoints(&http, &issuer, app).await?;
    let endpoint = |name: &str| match says[name].as_str() {
        Some(named) => open_to(named, app),
        None => other("Its sign-in is missing a part."),
    };
    let mut page = endpoint("authorization_endpoint")?;
    let token_endpoint = endpoint("token_endpoint")?;
    let safe = texts(&says["code_challenge_methods_supported"]);
    if !safe.iter().any(|m| m == "S256") {
        return other(
            "Its sign-in isn't safe enough: it doesn't say it checks who picks up the answer (PKCE).",
        );
    }
    let mut scopes = challenge.scopes.clone();
    if scopes.is_empty() {
        scopes = supported;
    }
    // So the sign-in lasts.
    let offline = "offline_access".to_owned();
    if texts(&says["scopes_supported"]).contains(&offline) && !scopes.contains(&offline) {
        scopes.push(offline);
    }
    let client = match known.filter(|k| k.issuer == issuer && k.redirect == redirect) {
        Some(known) => known.clone(),
        None => register(&http, &says, app, redirect, &scopes).await?,
    };

    let verifier = random(32);
    let state = random(32);
    let hashed = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    {
        let mut query = page.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", redirect)
            .append_pair("state", &state)
            .append_pair("code_challenge", &hashed)
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", &resource);
        if !scopes.is_empty() {
            query.append_pair("scope", &scopes.join(" "));
        }
    }
    let revocation_endpoint = endpoint("revocation_endpoint").ok();
    let pending = Pending {
        state,
        verifier,
        says_issuer: says["authorization_response_iss_parameter_supported"] == true,
        client,
        scopes,
        resource,
        token_endpoint,
        revocation_endpoint,
    };
    Ok((page, pending))
}

/// What the browser came back with.
#[derive(Debug, Default, Deserialize)]
pub struct Returned {
    pub state: Option<String>,
    code: Option<String>,
    iss: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

impl Pending {
    /// Ends the sign-in with what the browser came back with.
    pub async fn finish(self, returned: Returned) -> Result<Tokens> {
        // Nothing else in an answer of someone else's counts.
        let from_them = match &returned.iss {
            Some(iss) => *iss == self.client.issuer,
            None => !self.says_issuer,
        };
        if !from_them || returned.state.as_deref() != Some(self.state.as_str()) {
            return other("That answer isn't from the sign-in you started. Try again.");
        }
        if let Some(error) = returned.error {
            let said = json!({ "error": error, "error_description": returned.error_description });
            return other(match said["error"].as_str() {
                Some("access_denied") => "You didn't let spark-rs in.".into(),
                _ => format!("The sign-in didn't work: {}", reason(&said, 0)),
            });
        }
        let Some(code) = returned.code else {
            return other("The sign-in came back without an answer. Try again.");
        };
        let mut tokens = Tokens {
            client: self.client,
            access: String::new(),
            refresh: None,
            expires: None,
            scopes: self.scopes,
            resource: self.resource,
            token_endpoint: self.token_endpoint,
            revocation_endpoint: self.revocation_endpoint,
        };
        let form = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &tokens.client.redirect.clone()),
            ("code_verifier", &self.verifier),
        ];
        match tokens.ask(&form).await {
            Ok(()) => Ok(tokens),
            Err((e, _)) => Err(e),
        }
    }
}

impl Tokens {
    /// Whether the access token has ended, or is about to.
    pub fn ended(&self) -> bool {
        self.expires.is_some_and(|at| at - EARLY_MS < now_ms())
    }

    /// Gets a new access token.
    pub async fn renew(&mut self) -> Result<(), Refused> {
        let Some(refresh) = self.refresh.clone() else {
            return Err(Refused::Over);
        };
        let form = [("grant_type", "refresh_token"), ("refresh_token", &refresh)];
        self.ask(&form).await.map_err(|(e, over)| {
            if over {
                Refused::Over
            } else {
                Refused::Failed(e)
            }
        })
    }

    /// Asks for tokens. An error comes with whether it's final.
    async fn ask(&mut self, form: &[(&str, &str)]) -> Result<(), (Error, bool)> {
        let mut form = form.to_vec();
        form.push(("resource", &self.resource));
        let response = self
            .client
            .send(&self.token_endpoint, form)
            .await
            .map_err(|e| (e, false))?;
        let status = response.status();
        let said = read(response).await.map_err(|e| (e, false))?;
        let said: Value = serde_json::from_slice(&said).unwrap_or_default();
        let Some(access) = said["access_token"]
            .as_str()
            .filter(|_| status.is_success())
        else {
            let why = format!(
                "The sign-in didn't work: {}",
                reason(&said, status.as_u16())
            );
            let over = ["invalid_grant", "invalid_client", "unauthorized_client"];
            return Err((Error::Other(why), over.iter().any(|e| said["error"] == *e)));
        };
        self.access = access.to_owned();
        // It may be good for once, and come with the next.
        if let Some(next) = said["refresh_token"].as_str() {
            self.refresh = Some(next.to_owned());
        }
        let lasts = &said["expires_in"];
        let lasts = lasts.as_i64().or_else(|| lasts.as_str()?.parse().ok());
        self.expires = lasts.map(|s| now_ms().saturating_add(s.saturating_mul(1000)));
        if let Some(given) = said["scope"].as_str() {
            self.scopes = given.split_whitespace().map(str::to_owned).collect();
        }
        Ok(())
    }

    /// Tells the app the sign-in is over, if it wants to know.
    pub async fn revoke(&self) {
        let Some(place) = &self.revocation_endpoint else {
            return;
        };
        let (token, kind) = match &self.refresh {
            Some(refresh) => (refresh, "refresh_token"),
            None => (&self.access, "access_token"),
        };
        let form = vec![("token", token.as_str()), ("token_type_hint", kind)];
        let _ = self.client.send(place, form).await;
    }
}

impl Registered {
    async fn send(&self, to: &Url, mut form: Vec<(&str, &str)>) -> Result<Response> {
        let mut post = http().post(to.clone()).header(ACCEPT, "application/json");
        match &self.secret {
            Some(secret) if !self.in_body => {
                let part = |text: &str| byte_serialize(text.as_bytes()).collect::<String>();
                let both = format!("{}:{}", part(&self.id), part(secret));
                let both = format!("Basic {}", STANDARD.encode(both));
                post = post.header("Authorization", both);
            }
            secret => {
                form.push(("client_id", &self.id));
                if let Some(secret) = secret {
                    form.push(("client_secret", secret));
                }
            }
        }
        Ok(post.form(&form).send().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use axum::extract::{Form, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};

    const BACK: &str = "https://box.example/connected";

    /// The headers and the form of a request.
    type Asked = (HeaderMap, HashMap<String, String>);

    #[derive(Clone)]
    struct Issuer {
        at: String,
        /// What it says of itself, over the usual.
        differs: Value,
        asked: Arc<Mutex<Vec<Asked>>>,
        registered: Arc<Mutex<Vec<Value>>>,
    }

    async fn issuer(differs: Value) -> (Url, Issuer) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let issuer = Issuer {
            at: at.clone(),
            differs,
            asked: Arc::default(),
            registered: Arc::default(),
        };
        let resource = async |State(i): State<Issuer>| {
            Json(json!({
                "resource": format!("{}/mcp", i.at), "authorization_servers": [i.at],
                "scopes_supported": ["all"],
            }))
        };
        let itself = async |State(i): State<Issuer>| {
            let at = &i.at;
            let mut says = json!({
                "issuer": at, "authorization_endpoint": format!("{at}/authorize?x=1"),
                "token_endpoint": format!("{at}/token"), "registration_endpoint": format!("{at}/register"),
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
            });
            for (key, value) in i.differs.as_object().unwrap() {
                says[key] = value.clone();
            }
            Json(says)
        };
        let register = async |State(i): State<Issuer>, Json(asked): Json<Value>| {
            let method = asked["token_endpoint_auth_method"].clone();
            i.registered.lock().unwrap().push(asked);
            Json(
                json!({ "client_id": "me", "client_secret": "s:1", "token_endpoint_auth_method": method }),
            )
        };
        let token = async |State(i): State<Issuer>,
                           headers: HeaderMap,
                           Form(asked): Form<HashMap<String, String>>| {
            i.asked.lock().unwrap().push((headers, asked.clone()));
            let old = asked.get("refresh_token").is_some_and(|t| t != "r1");
            if old {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "invalid_grant" })),
                );
            }
            let number = i.asked.lock().unwrap().len();
            let said = json!({ "access_token": format!("a{number}"), "refresh_token": format!("r{number}"),
                "expires_in": if number == 1 { 1 } else { 3600 } });
            (StatusCode::OK, Json(said))
        };
        let routes = Router::new()
            .route("/.well-known/oauth-protected-resource/mcp", get(resource))
            .route("/.well-known/oauth-authorization-server", get(itself))
            .route("/register", post(register))
            .route("/token", post(token))
            .with_state(issuer.clone());
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        (Url::parse(&format!("{at}/mcp")).unwrap(), issuer)
    }

    fn back(pending: &Pending) -> Returned {
        Returned {
            state: Some(pending.state.clone()),
            code: Some("c0de".into()),
            ..Returned::default()
        }
    }

    async fn failure(differs: Value) -> String {
        let (app, _) = issuer(differs).await;
        match begin(&app, &Challenge::default(), BACK, None).await {
            Ok(_) => panic!("it began"),
            Err(e) => e.to_string(),
        }
    }

    #[tokio::test]
    async fn signs_in_and_stays_signed_in() {
        let (app, issuer) = issuer(json!({ "scopes_supported": ["offline_access"] })).await;
        let (page, pending) = begin(&app, &Challenge::default(), BACK, None)
            .await
            .unwrap();
        let query: HashMap<_, _> = page.query_pairs().into_owned().collect();
        assert_eq!(query["x"], "1");
        assert_eq!(query["client_id"], "me");
        assert_eq!(query["redirect_uri"], BACK);
        assert_eq!(query["scope"], "all offline_access");
        assert_eq!(query["resource"], app.as_str());
        assert_eq!(
            issuer.registered.lock().unwrap()[0]["application_type"],
            "web"
        );
        let answer = back(&pending);
        let mut tokens = pending.finish(answer).await.unwrap();
        {
            let asked = issuer.asked.lock().unwrap();
            let form = &asked[0].1;
            assert_eq!(
                (form["code"].as_str(), form["client_id"].as_str()),
                ("c0de", "me")
            );
            assert_eq!(form["resource"], app.as_str());
            let hashed = URL_SAFE_NO_PAD.encode(Sha256::digest(&form["code_verifier"]));
            assert_eq!(query["code_challenge"], hashed);
        }
        assert_eq!(tokens.access, "a1");
        assert!(tokens.ended());
        tokens.renew().await.unwrap();
        assert_eq!(tokens.access, "a2");
        assert!(!tokens.ended());
        assert!(matches!(tokens.renew().await, Err(Refused::Over)));

        // Signing in again, it's known there, but not with another address.
        let known = Some(&tokens.client);
        let asks = Challenge {
            scopes: vec!["more".into()],
            ..Challenge::default()
        };
        let (page, _) = begin(&app, &asks, BACK, known).await.unwrap();
        assert!(page.as_str().contains("scope=more+offline_access"));
        assert_eq!(issuer.registered.lock().unwrap().len(), 1);
        begin(&app, &asks, "http://localhost:1/connected", known)
            .await
            .unwrap();
        let registered = issuer.registered.lock().unwrap();
        assert_eq!(registered.len(), 2);
        assert_eq!(registered[1]["application_type"], "native");
    }

    #[tokio::test]
    async fn a_secret_goes_where_its_wanted() {
        for (method, in_header) in [("client_secret_basic", true), ("client_secret_post", false)] {
            let differs = json!({ "token_endpoint_auth_methods_supported": [method] });
            let (app, issuer) = issuer(differs).await;
            let (_, pending) = begin(&app, &Challenge::default(), BACK, None)
                .await
                .unwrap();
            let answer = back(&pending);
            pending.finish(answer).await.unwrap();
            let asked = issuer.asked.lock().unwrap();
            let (headers, form) = &asked[0];
            let basic = headers.get("authorization").map(|v| v.to_str().unwrap());
            let expected = format!("Basic {}", STANDARD.encode("me:s%3A1"));
            assert_eq!(basic, in_header.then_some(expected.as_str()));
            assert_eq!(form.get("client_secret").is_some(), !in_header);
        }
    }

    #[tokio::test]
    async fn only_the_issuers_own_answer_counts() {
        let (app, issuer) =
            issuer(json!({ "authorization_response_iss_parameter_supported": true })).await;
        for (iss, state, ok) in [
            (Some(issuer.at.clone()), true, true),
            (Some("https://evil.example".into()), true, false),
            (None, true, false),
            (Some(issuer.at.clone()), false, false),
        ] {
            let (_, pending) = begin(&app, &Challenge::default(), BACK, None)
                .await
                .unwrap();
            let mut answer = back(&pending);
            answer.iss = iss;
            if !state {
                answer.state = Some("guess".into());
            }
            assert_eq!(pending.finish(answer).await.is_ok(), ok);
        }
        let (_, pending) = begin(&app, &Challenge::default(), BACK, None)
            .await
            .unwrap();
        let mut answer = back(&pending);
        answer.iss = Some(issuer.at.clone());
        answer.error = Some("access_denied".into());
        let Err(e) = pending.finish(answer).await else {
            panic!("it was denied");
        };
        assert_eq!(e.to_string(), "You didn't let spark-rs in.");
    }

    #[tokio::test]
    async fn a_sign_in_that_isnt_right_doesnt_begin() {
        let said = failure(json!({ "issuer": "https://honest.example" })).await;
        assert!(said.contains("doesn't say how"), "{said}");
        let said = failure(json!({ "code_challenge_methods_supported": ["plain"] })).await;
        assert!(said.contains("PKCE"), "{said}");
        let said = failure(json!({ "registration_endpoint": null })).await;
        assert!(said.contains("programs it knows"), "{said}");
        let said = failure(json!({ "authorization_endpoint": "javascript:alert(1)" })).await;
        assert!(said.contains("doesn't go to"), "{said}");
    }

    #[test]
    fn an_app_is_known_by_its_own_address() {
        let app = Url::parse("https://a.example/api/mcp").unwrap();
        for ok in [
            "https://a.example/api/mcp",
            "https://a.example/api",
            "https://a.example",
        ] {
            assert!(covers(ok, &app), "{ok}");
        }
        for bad in [
            "https://b.example/api/mcp",
            "https://a.example/ap",
            "https://a.example/api/mcp/x",
            "",
        ] {
            assert!(!covers(bad, &app), "{bad}");
        }
        let issuer = Url::parse("https://a.example/t1").unwrap();
        assert_eq!(
            well_known(&issuer, "openid-configuration", true).as_str(),
            "https://a.example/t1/.well-known/openid-configuration"
        );
        assert_eq!(
            well_known(&issuer, "openid-configuration", false).as_str(),
            "https://a.example/.well-known/openid-configuration/t1"
        );
    }
}
