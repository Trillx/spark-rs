//! Finds the user's server on their tailnet, so they needn't type an address.

use std::process::Stdio;
use std::time::Duration;

use futures_util::future::join_all;
use serde::Deserialize;
use tokio::process::Command;
use tokio::time::timeout;
use url::Url;

/// Tailscale's command, where its installers put it.
const TAILSCALE: [&str; 3] = [
    "tailscale",
    r"C:\Program Files\Tailscale\tailscale.exe",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
];
const TAILSCALE_WAIT: Duration = Duration::from_secs(5);
/// What `spark-server setup` shares a server at: the first of these that's
/// free, and few computers share this many things.
const PORTS: [u16; 9] = [443, 8443, 8444, 8445, 8446, 8447, 8448, 8449, 8450];
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// The addresses of the servers on the user's own computers that are on now.
/// None without Tailscale.
pub async fn find() -> Vec<Url> {
    let Some(status) = status().await else {
        return Vec::new();
    };
    let client = reqwest::Client::builder()
        .user_agent("spark-rs")
        .timeout(ANSWER_WAIT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the TLS backend loads");
    let addresses = addresses(&status);
    let ours = addresses.iter().map(|address| is_ours(&client, address));
    let ours = join_all(ours).await;
    let mut found = addresses;
    let mut ours = ours.into_iter();
    found.retain(|_| ours.next() == Some(true));
    found
}

async fn status() -> Option<String> {
    for program in TAILSCALE {
        let mut command = Command::new(program);
        command
            .args(["status", "--json"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        if let Ok(Ok(out)) = timeout(TAILSCALE_WAIT, command.output()).await
            && out.status.success()
        {
            return String::from_utf8(out.stdout).ok();
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    #[serde(rename = "Self")]
    this: Computer,
    #[serde(default)]
    peer: Option<std::collections::BTreeMap<String, Computer>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Computer {
    #[serde(default, rename = "DNSName")]
    name: String,
    #[serde(default, rename = "UserID")]
    user: i64,
    #[serde(default)]
    online: bool,
    #[serde(default, rename = "OS")]
    os: String,
}

/// Where a server could be, from `tailscale status --json`: on this user's
/// computers of a kind it runs on. Nobody else's are asked.
fn addresses(status: &str) -> Vec<Url> {
    let Ok(status) = serde_json::from_str::<Status>(status) else {
        return Vec::new();
    };
    let peers = status.peer.unwrap_or_default().into_values();
    let theirs = peers.filter(|peer| {
        peer.user == status.this.user
            && peer.online
            && !matches!(peer.os.as_str(), "windows" | "iOS" | "android" | "tvOS")
    });
    theirs
        .flat_map(|peer| {
            let name = peer.name.trim_end_matches('.').to_owned();
            PORTS.map(|port| format!("https://{name}:{port}/"))
        })
        .filter_map(|address| Url::parse(&address).ok())
        .collect()
}

/// Whether the web app that opens at `address` is spark-rs.
async fn is_ours(client: &reqwest::Client, address: &Url) -> bool {
    #[derive(Deserialize)]
    struct App {
        name: String,
    }
    let Ok(url) = address.join("app.webmanifest") else {
        return false;
    };
    let Ok(answer) = client.get(url).send().await else {
        return false;
    };
    answer.status().is_success()
        && answer
            .json::<App>()
            .await
            .is_ok_and(|app| app.name == "spark-rs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_users_own_computers_are_asked() {
        let status = r#"{
            "BackendState": "Running",
            "Self": {"DNSName": "pc.tail1234.ts.net.", "UserID": 7, "OS": "windows", "Online": true},
            "Peer": {
                "a": {"DNSName": "server.tail1234.ts.net.", "UserID": 7, "OS": "linux", "Online": true},
                "b": {"DNSName": "phone.tail1234.ts.net.", "UserID": 7, "OS": "iOS", "Online": true},
                "c": {"DNSName": "off.tail1234.ts.net.", "UserID": 7, "OS": "linux", "Online": false},
                "d": {"DNSName": "anas.tail1234.ts.net.", "UserID": 8, "OS": "linux", "Online": true}
            }
        }"#;
        let found = addresses(status);
        assert_eq!(found.len(), PORTS.len());
        assert_eq!(found[0].as_str(), "https://server.tail1234.ts.net/");
        assert_eq!(found[1].as_str(), "https://server.tail1234.ts.net:8443/");
        assert!(addresses("{}").is_empty());
        assert!(addresses(r#"{"Self": {"UserID": 7}, "Peer": null}"#).is_empty());
    }
}
