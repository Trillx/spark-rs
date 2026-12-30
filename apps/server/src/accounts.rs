//! Signing the server in to mail accounts, and adding accounts to it.

use std::future::Future;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow, bail};
use spark_mail::engine::{client_secret_key, gmail_servers, password_key};
use spark_mail::{AccountConfig, Engine, Error, Service, google, imap};
use spark_store::{Account, AccountKind, Store};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use url::Url;

use crate::cli::Folders;
use crate::terminal::Terminal;
use crate::web;

const GMAIL_PASSWORDS: &str = "https://myaccount.google.com/apppasswords";
const GOOGLE_HELP: &str = "https://git.cafe/michael/spark-rs#sign-in-with-google";
const MICROSOFT_HELP: &str = "https://git.cafe/michael/spark-rs#accounts";

/// Signs in to an account the mailbox has already.
pub async fn sign_in(folders: &Folders, account: &Account, terminal: &mut Terminal) -> Result<()> {
    match spark_mail::engine::config(account)? {
        AccountConfig::Imap {
            google: Some(id), ..
        } => {
            let known = google::Client::built_in().is_some_and(|c| c.id == id)
                || folders
                    .secrets()?
                    .get(&client_secret_key(account.id))
                    .is_ok_and(|secret| secret.is_some());
            let client = if known {
                None
            } else {
                println!("{} signs in with this Google client:\n{id}", account.email);
                let secret = terminal.password("Its client secret:")?;
                Some(google::Client::new(&id, &secret)?)
            };
            let engine = engine(folders)?;
            let (open, port) = browser();
            let sign_in = engine.reconnect_google_account(account.id, client, open);
            in_browser(terminal, port, sign_in).await?;
        }
        AccountConfig::Imap { username, imap, .. } => {
            let gmail = account.kind == AccountKind::Gmail;
            if gmail {
                println!("Gmail wants an app password. Make one at {GMAIL_PASSWORDS}");
            }
            let typed = terminal.password(&format!("Password for {}:", account.email))?;
            // Google shows app passwords in groups of four with spaces.
            let password = if gmail {
                typed.split_whitespace().collect()
            } else {
                typed.trim().to_owned()
            };
            let mut session = imap::login(&imap, &username, &password).await?;
            let _ = session.logout().await;
            folders
                .secrets()?
                .set(&password_key(account.id), &password)?;
        }
        AccountConfig::Microsoft { .. } => {
            let engine = engine(folders)?;
            let (open, port) = browser();
            let sign_in = engine.reconnect_microsoft_account(account.id, open);
            in_browser(terminal, port, sign_in).await?;
        }
    }
    println!("✓ Signed in to {}.", account.email);
    Ok(())
}

/// Asks for an account the mailbox doesn't have, and adds it once it opens.
pub async fn add(folders: &Folders, terminal: &mut Terminal) -> Result<()> {
    let kinds = [
        "Gmail",
        "Microsoft 365 (work or school)",
        "Another one (IMAP)",
    ];
    let engine = engine(folders)?;
    let account = match terminal.choose("What kind of account?", &kinds).await? {
        0 if with_google(terminal).await? => {
            let client = match google::Client::built_in() {
                Some(client) => client,
                None => {
                    println!(
                        "This takes a client of your own from Google Cloud.\nHow: {GOOGLE_HELP}"
                    );
                    let id = terminal.need("Client ID:").await?;
                    google::Client::new(&id, &terminal.password("Client secret:")?)?
                }
            };
            let (open, port) = browser();
            let adding = engine.add_google_account(&client, "", open);
            in_browser(terminal, port, adding).await?
        }
        0 => {
            let email = new_address(&engine, terminal).await?;
            println!("Gmail wants an app password. Make one at {GMAIL_PASSWORDS}");
            let password = terminal.password("App password:")?;
            let (imap, smtp) = gmail_servers();
            engine
                .add_password_account(AccountKind::Gmail, &email, &password, "", imap, smtp)
                .await?
        }
        1 => {
            println!(
                "Your organization has to allow spark-rs first. The two ids come from there.\n\
                 How: {MICROSOFT_HELP}"
            );
            let client = terminal.need("Application (client) ID:").await?;
            let tenant = terminal
                .need("Directory (tenant) ID, or your organization's domain:")
                .await?;
            let (open, port) = browser();
            let adding = engine.add_microsoft_account(&client, &tenant, "", open);
            in_browser(terminal, port, adding).await?
        }
        _ => {
            let email = new_address(&engine, terminal).await?;
            let password = terminal.password("Password:")?;
            let domain = email.rsplit('@').next().unwrap_or_default();
            let imap = terminal
                .or(
                    "Server for incoming mail (IMAP):",
                    &format!("imap.{domain}"),
                )
                .await?;
            let smtp = terminal
                .or(
                    "Server for outgoing mail (SMTP):",
                    &format!("smtp.{domain}"),
                )
                .await?;
            let (mut imap, mut smtp) = (server(&imap, 993)?, server(&smtp, 465)?);
            loop {
                let kind = AccountKind::Imap;
                let added = engine
                    .add_password_account(kind, &email, &password, "", imap.clone(), smtp.clone())
                    .await;
                let untrusted = match added {
                    Err(Error::Certificate(untrusted)) => untrusted,
                    added => break added?,
                };
                println!("{}", Error::Certificate(untrusted.clone()));
                println!("Its fingerprint: {}", untrusted.fingerprint);
                let trust = "Trust it anyway? Only do that if the server is your own.";
                if !terminal.yes(trust, false).await? {
                    bail!("{email} wasn't added.");
                }
                let server = match untrusted.service {
                    Service::Imap => &mut imap,
                    Service::Smtp => &mut smtp,
                };
                server.trusted_cert = Some(untrusted.fingerprint);
            }
        }
    };
    println!("✓ Signed in to {}.", account.email);
    Ok(())
}

/// Whether to sign in to Gmail with Google in a browser, rather than with an
/// app password.
async fn with_google(terminal: &mut Terminal) -> Result<bool> {
    let ways = ["With Google, in a browser", "With an app password"];
    Ok(terminal.choose("How do you sign in?", &ways).await? == 0)
}

fn engine(folders: &Folders) -> Result<Engine> {
    let store = Store::open(&folders.mailbox())?;
    Ok(Engine::new(Arc::new(Mutex::new(store)), folders.secrets()?).second_copy())
}

async fn new_address(engine: &Engine, terminal: &mut Terminal) -> Result<String> {
    loop {
        let email = terminal.need("Email address:").await?;
        let accounts = engine.store().accounts()?;
        if accounts
            .iter()
            .any(|a| a.email.eq_ignore_ascii_case(&email))
        {
            println!("{email} is here already.");
        } else if email.contains('@') {
            return Ok(email);
        }
    }
}

/// A mail server as typed: a name, with its port if it isn't `usual`.
fn server(typed: &str, usual: u16) -> Result<imap::Server> {
    let (host, port) = match typed.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse()
                .map_err(|_| anyhow!("{typed} has no port number after the colon."))?,
        ),
        None => (typed, usual),
    };
    Ok(imap::Server::new(host, port))
}

/// Has the user open Google's or Microsoft's sign-in page, and says which port of this
/// computer the page comes back to.
fn browser() -> (
    impl FnOnce(&str) -> Result<(), String>,
    oneshot::Receiver<u16>,
) {
    let (tell_port, port) = oneshot::channel();
    let open = |address: &str| {
        println!(
            "\n1. Open this address in a browser on any computer, and sign in:\n\n{address}\n"
        );
        println!(
            "2. The browser ends on a page at localhost that can't open. Copy that \
             page's whole address, paste it here and press Enter:\n"
        );
        let port = redirect_port(address).ok_or("The sign-in address has no port")?;
        let _ = tell_port.send(port);
        Ok(())
    };
    (open, port)
}

/// The sign-in ends at an address on the computer the browser runs
/// on, which isn't this one: the user pastes it here, and it's passed on to
/// the sign-in that waits for it.
async fn in_browser<T>(
    terminal: &mut Terminal,
    port: oneshot::Receiver<u16>,
    sign_in: impl Future<Output = spark_mail::Result<T>>,
) -> Result<T> {
    let pasted = async {
        let Ok(port) = port.await else {
            return std::future::pending().await;
        };
        loop {
            let line = terminal.line().await?;
            match web::pasted_redirect(&line, port) {
                Some(url) => {
                    if let Err(e) = pass_on(&url, port).await {
                        println!("That didn't work: {e}");
                    }
                }
                None if line.is_empty() => {}
                None => println!("That address should start with http://localhost:{port}/"),
            }
        }
    };
    tokio::select! {
        signed_in = sign_in => Ok(signed_in?),
        stopped = pasted => stopped,
    }
}

/// The port of the `redirect_uri` in a sign-in address.
fn redirect_port(address: &str) -> Option<u16> {
    let address = Url::parse(address).ok()?;
    let (_, redirect) = address
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")?;
    Url::parse(&redirect).ok()?.port()
}

async fn pass_on(url: &Url, port: u16) -> Result<()> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_port_the_browser_comes_back_to() {
        let address = "https://login.microsoftonline.com/t/oauth2/v2.0/authorize?client_id=a&redirect_uri=http%3A%2F%2Flocalhost%3A40123&state=x";
        assert_eq!(redirect_port(address), Some(40123));
        assert_eq!(redirect_port("https://example.com/"), None);
    }

    #[test]
    fn a_mail_server_may_come_with_its_port() {
        let at = |typed| server(typed, 993).map(|s| (s.host, s.port)).unwrap();
        assert_eq!(at("mail.example.com"), ("mail.example.com".into(), 993));
        assert_eq!(at("mail.example.com:143"), ("mail.example.com".into(), 143));
        assert!(server("mail.example.com:imap", 993).is_err());
    }
}
