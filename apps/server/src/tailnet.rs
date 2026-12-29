//! What `setup` asks of Tailscale, which puts the server's address on the
//! user's own devices and carries the mailbox over from their PC.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// The usual port first, then those other programs seldom use.
const HTTPS_PORTS: [u16; 2] = [443, 8443];
const MORE_HTTPS_PORTS: std::ops::Range<u16> = 8444..8500;

/// What a command printed. An error has what it complained about.
pub fn output(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("Couldn't run {program}"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!("{program} {}: {}", args.join(" "), said.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Runs a command in the user's sight, so it can ask them things.
pub fn show(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("Couldn't run {program}"))?;
    if !status.success() {
        bail!("`{program} {}` didn't work.", args.join(" "));
    }
    Ok(())
}

/// As `show`, as the administrator.
pub fn show_as_root(program: &str, args: &[&str]) -> Result<()> {
    if user_id() == 0 {
        return show(program, args);
    }
    let mut with_sudo = vec![program];
    with_sudo.extend(args);
    show("sudo", &with_sudo)
}

pub fn user_id() -> u32 {
    fs::metadata("/proc/self").map_or(0, |me| me.uid())
}

pub fn user_name() -> Result<String> {
    output("id", &["-un"])
}

pub enum State {
    Missing,
    /// Installed, but not connected.
    Off,
    On(Computer),
}

/// This computer in the tailnet.
pub struct Computer {
    /// Its whole name, `server.tail1234.ts.net`.
    pub name: String,
    pub https: bool,
}

impl Computer {
    /// The name the user's other devices know it by.
    pub fn short(&self) -> &str {
        self.name.split('.').next().unwrap_or(&self.name)
    }
}

pub fn state() -> Result<State> {
    match Command::new("tailscale").arg("version").output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::Missing),
        _ => {}
    }
    // It fails while Tailscale's service is stopped.
    let Ok(status) = output("tailscale", &["status", "--json"]) else {
        return Ok(State::Off);
    };
    read_state(&status)
}

fn read_state(status: &str) -> Result<State> {
    let status: Value = serde_json::from_str(status).context("Couldn't read Tailscale's status")?;
    if status["BackendState"] != "Running" {
        return Ok(State::Off);
    }
    let name = status["Self"]["DNSName"].as_str().unwrap_or_default();
    if name.is_empty() {
        bail!("Tailscale has no name for this computer. Turn on MagicDNS in its admin console.");
    }
    Ok(State::On(Computer {
        name: name.trim_end_matches('.').to_owned(),
        https: status["CertDomains"]
            .as_array()
            .is_some_and(|c| !c.is_empty()),
    }))
}

/// Runs a `tailscale` command that only the administrator, or the user
/// Tailscale names as its operator, may.
pub fn command(args: &[&str]) -> Result<()> {
    let prefs = output("tailscale", &["debug", "prefs"]).unwrap_or_default();
    let prefs: Value = serde_json::from_str(&prefs).unwrap_or_default();
    if prefs["OperatorUser"].as_str() == Some(&user_name()?) {
        show("tailscale", args)
    } else {
        show_as_root("tailscale", args)
    }
}

/// Moves the files other devices sent to this one into `dir`.
pub fn take_files(dir: &Path) -> Result<()> {
    let to = dir.to_str().context("That folder's name isn't text")?;
    command(&["file", "get", "--conflict=rename", to])?;
    let others = fs::read_dir(dir)?.filter_map(|file| file.ok()?.metadata().ok());
    if others.into_iter().any(|file| file.uid() != user_id()) {
        let me = user_id().to_string();
        show_as_root("chown", &["-R", &me, to])?;
    }
    Ok(())
}

/// Puts `port` of this computer on the tailnet, and returns the HTTPS port
/// it's at. One that's in use is never taken over.
pub fn share(port: u16) -> Result<u16> {
    let serving = || output("tailscale", &["serve", "status", "--json"]);
    let before = serving()?;
    if let Some(https) = shared_at(&before, port)? {
        return Ok(https);
    }
    let https = free_port(&before, &listening()).context("Every HTTPS port that suits is taken")?;
    command(&[
        "serve",
        "--bg",
        &format!("--https={https}"),
        &format!("http://127.0.0.1:{port}"),
    ])?;
    shared_at(&serving()?, port)?.context("Tailscale didn't share the server")
}

/// The HTTPS port `port` is on the tailnet at, from `tailscale serve
/// status --json`.
fn shared_at(serving: &str, port: u16) -> Result<Option<u16>> {
    let serving: Value = serde_json::from_str(serving).context("Couldn't read Tailscale's list")?;
    let targets = ["127.0.0.1", "localhost"].map(|host| format!("http://{host}:{port}"));
    let sites = serving["Web"].as_object().into_iter().flatten();
    for (site, web) in sites {
        let target = web["Handlers"]["/"]["Proxy"].as_str().unwrap_or_default();
        if !targets.iter().any(|t| t == target.trim_end_matches('/')) {
            continue;
        }
        if serving["AllowFunnel"][site] == true {
            bail!(
                "Tailscale Funnel shows the server to the whole internet, at {site}. \
                 Turn that off first: see `tailscale funnel status`."
            );
        }
        if let Some(https) = site.rsplit(':').next().and_then(|p| p.parse().ok()) {
            return Ok(Some(https));
        }
    }
    Ok(None)
}

fn free_port(serving: &str, listening: &HashSet<u16>) -> Option<u16> {
    let serving: Value = serde_json::from_str(serving).ok()?;
    // `tailscale serve` without --bg lists what it shares apart.
    let running = serving["Foreground"].as_object().into_iter().flatten();
    let taken: HashSet<u16> = running
        .map(|(_, shared)| shared)
        .chain([&serving])
        .filter_map(|shared| shared["TCP"].as_object())
        .flat_map(|ports| ports.keys().filter_map(|p| p.parse().ok()))
        .collect();
    HTTPS_PORTS
        .into_iter()
        .chain(MORE_HTTPS_PORTS)
        .find(|port| !taken.contains(port) && !listening.contains(port))
}

/// The ports programs on this computer answer at.
fn listening() -> HashSet<u16> {
    ["/proc/net/tcp", "/proc/net/tcp6"]
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .flat_map(|table| read_listening(&table))
        .collect()
}

fn read_listening(table: &str) -> Vec<u16> {
    const LISTEN: &str = "0A";
    let port = |line: &str| {
        let mut columns = line.split_whitespace().skip(1);
        let (local, _, state) = (columns.next()?, columns.next()?, columns.next()?);
        let (_, port) = local.rsplit_once(':')?;
        (state == LISTEN)
            .then(|| u16::from_str_radix(port, 16).ok())
            .flatten()
    };
    table.lines().filter_map(port).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVING: &str = r#"{
        "TCP": {"443": {"HTTPS": true}, "8444": {"HTTPS": true}},
        "Web": {
            "server.tail1234.ts.net:443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:8317"}}},
            "server.tail1234.ts.net:8444": {"Handlers": {
                "/": {"Proxy": "http://127.0.0.1:8377"}, "/a": {"Proxy": "http://127.0.0.1:9000"}
            }}
        },
        "Foreground": {"a1": {"TCP": {"8443": {"HTTPS": true}}}}
    }"#;

    #[test]
    fn a_port_in_use_is_never_taken_over() {
        let none = HashSet::new();
        assert_eq!(free_port("{}", &none), Some(443));
        assert_eq!(free_port("{}", &HashSet::from([443])), Some(8443));
        assert_eq!(free_port(SERVING, &none), Some(8445));
        assert_eq!(free_port(SERVING, &HashSet::from([8445])), Some(8446));
    }

    #[test]
    fn finds_where_the_server_is_shared() {
        assert_eq!(shared_at("{}", 8377).unwrap(), None);
        assert_eq!(shared_at(SERVING, 8377).unwrap(), Some(8444));
        assert_eq!(shared_at(SERVING, 8317).unwrap(), Some(443));
        assert_eq!(shared_at(SERVING, 9000).unwrap(), None, "only in a folder");
        let public = SERVING.replacen(
            '{',
            r#"{"AllowFunnel": {"server.tail1234.ts.net:8444": true},"#,
            1,
        );
        assert!(shared_at(&public, 8377).is_err());
        assert_eq!(shared_at(&public, 8317).unwrap(), Some(443));
    }

    #[test]
    fn reads_whether_tailscale_is_connected() {
        let on = r#"{"BackendState": "Running", "CertDomains": ["server.tail1234.ts.net"],
            "Self": {"DNSName": "server.tail1234.ts.net."}}"#;
        let State::On(computer) = read_state(on).unwrap() else {
            panic!("it's connected");
        };
        assert_eq!(computer.name, "server.tail1234.ts.net");
        assert_eq!(computer.short(), "server");
        assert!(computer.https);
        let off = r#"{"BackendState": "NeedsLogin", "Self": {"DNSName": ""}}"#;
        assert!(matches!(read_state(off), Ok(State::Off)));
    }

    #[test]
    fn reads_the_ports_programs_answer_at() {
        let table = "  sl  local_address rem_address   st tx_queue\n   \
             0: 0100007F:20B9 00000000:0000 0A 00000000:00000000\n   \
             1: 0100007F:20BA 0100007F:C350 01 00000000:00000000\n";
        assert_eq!(read_listening(table), [8377]);
    }
}
