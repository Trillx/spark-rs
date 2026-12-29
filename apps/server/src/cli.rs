//! The commands: running the server, and setting it up.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use spark_mail::engine::{password_key, token_key};
use spark_mail::{AccountConfig, Engine, imap};
use spark_store::{Account, Store, now_ms};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use crate::devices::Devices;
use crate::files::{self, Secrets};
use crate::sync::{self, Server};
use crate::web;

const PORT: u16 = 8377;

#[derive(Parser)]
#[command(
    name = "spark-server",
    version,
    about = "spark-rs on a computer that's always on: new mail notifies your phone."
)]
struct Cli {
    /// Keep everything in this folder, instead of the usual ones.
    #[arg(long, global = true, value_name = "DIR")]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server, on this computer only: `tailscale serve` shares it
    /// with your devices.
    Run {
        #[arg(long, default_value_t = PORT)]
        port: u16,
    },
    /// Start from a copy of the desktop app's mailbox, mail.sqlite. Quit
    /// spark-rs before you copy it, and copy mail.sqlite-wal too if it's
    /// there: it holds the latest changes.
    Import {
        file: PathBuf,
        /// Replace the mailbox that's here.
        #[arg(long)]
        replace: bool,
    },
    /// List the accounts, and whether the server is signed in to them.
    Accounts,
    /// Sign the server in to one of the accounts.
    SignIn { email: String },
    /// Print a code that lets one phone or computer in.
    Pair,
    /// List the phones and computers that are let in.
    Devices,
    /// Lock one of them out, by its number in `devices`.
    Forget { id: u32 },
}

struct Folders {
    data: PathBuf,
    config: PathBuf,
}

impl Folders {
    fn open(home: Option<PathBuf>) -> Result<Self> {
        let usual = |dir: Option<PathBuf>| {
            dir.map(|dir| dir.join("spark-server"))
                .ok_or_else(|| anyhow!("Couldn't find your home folder. Use --home."))
        };
        let folders = match home {
            Some(home) => Self {
                data: home.join("data"),
                config: home.join("config"),
            },
            None => Self {
                data: usual(dirs::data_dir())?,
                config: usual(dirs::config_dir())?,
            },
        };
        files::private_dir(&folders.data)?;
        files::private_dir(&folders.config)?;
        Ok(folders)
    }

    fn mailbox(&self) -> PathBuf {
        self.data.join("mail.sqlite")
    }

    fn secrets(&self) -> Result<Arc<Secrets>> {
        Ok(Arc::new(Secrets::open(&self.data, &self.config)?))
    }

    fn accounts(&self) -> Result<(Store, Vec<Account>)> {
        if !self.mailbox().exists() {
            bail!("There's no mailbox yet. Bring one with: spark-server import <mail.sqlite>");
        }
        let store = Store::open(&self.mailbox()).context("Couldn't open the mailbox")?;
        let accounts = store.accounts()?;
        Ok((store, accounts))
    }
}

#[tokio::main]
pub async fn main() -> Result<()> {
    let cli = Cli::parse();
    let folders = Folders::open(cli.home)?;
    let devices = Devices::open(&folders.data);
    match cli.command {
        Command::Run { port } => run(&folders, port).await,
        Command::Import { file, replace } => import(&folders, &file, replace),
        Command::Accounts => {
            let secrets = folders.secrets()?;
            for account in folders.accounts()?.1 {
                let state = if sync::signed_in(&secrets, &account) {
                    "signed in"
                } else {
                    "not signed in"
                };
                println!("{}  {}  {state}", account.email, account.label);
            }
            Ok(())
        }
        Command::SignIn { email } => sign_in(&folders, &email).await,
        Command::Pair => {
            println!("{}", devices.new_code(now_ms())?);
            eprintln!("Enter it in spark-rs on your phone within 10 minutes. It works once.");
            Ok(())
        }
        Command::Devices => {
            for device in devices.list()? {
                let push = if device.push.is_some() { "on" } else { "off" };
                println!("{}  {}  notifications {push}", device.id, device.name);
            }
            Ok(())
        }
        Command::Forget { id } => {
            if !devices.remove(id)? {
                bail!("There's no device {id}.");
            }
            Ok(())
        }
    }
}

async fn run(folders: &Folders, port: u16) -> Result<()> {
    let Some(_lock) = files::only_one(&folders.data)? else {
        bail!("spark-server is already running.");
    };
    folders.accounts()?;
    let server = Arc::new(Server::open(&folders.data, folders.secrets()?)?);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .with_context(|| format!("Couldn't listen on port {port}"))?;
    println!("spark-server is on http://localhost:{port}");
    let syncing = {
        let server = server.clone();
        async move {
            server.run().await?;
            // Without accounts, there's still the page.
            std::future::pending::<Result<()>>().await
        }
    };
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        ended = syncing => ended,
        ended = axum::serve(listener, web::app(server)).into_future() => Ok(ended?),
        _ = stop.recv() => Ok(()),
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

fn import(folders: &Folders, file: &Path, replace: bool) -> Result<()> {
    let Some(_lock) = files::only_one(&folders.data)? else {
        bail!("Stop spark-server first.");
    };
    let mailbox = folders.mailbox();
    let old = if mailbox.exists() {
        if !replace {
            bail!("There's a mailbox here already. To replace it, add --replace.");
        }
        folders.accounts()?.1
    } else {
        Vec::new()
    };
    let copy = folders.data.join("import.sqlite");
    let sides = |path: &Path| ["", "-wal", "-shm"].map(|end| format!("{}{end}", path.display()));
    for left in sides(&copy) {
        let _ = std::fs::remove_file(left);
    }
    let Some(store) = Store::copy(file, &copy)
        .with_context(|| format!("Couldn't read a mailbox from {}", file.display()))?
    else {
        bail!("A newer spark-rs made that mailbox. Update spark-server first.");
    };
    let accounts = store.accounts()?;
    // Closing it folds its -wal into the file.
    drop(store);
    // A sign-in never goes to another account that took its number.
    let secrets = folders.secrets()?;
    for id in sync::changed_accounts(&old, &accounts) {
        secrets.set(&password_key(id), "")?;
        secrets.set(&token_key(id), "")?;
    }
    for left in &sides(&mailbox)[1..] {
        let _ = std::fs::remove_file(left);
    }
    std::fs::rename(&copy, &mailbox)?;
    for account in &accounts {
        if !sync::signed_in(&secrets, account) {
            println!("Next: spark-server sign-in {}", account.email);
        }
    }
    Ok(())
}

async fn sign_in(folders: &Folders, email: &str) -> Result<()> {
    let (store, accounts) = folders.accounts()?;
    let account = accounts
        .into_iter()
        .find(|a| a.email.eq_ignore_ascii_case(email.trim()))
        .ok_or_else(|| anyhow!("There's no account {email} here. See: spark-server accounts"))?;
    let secrets = folders.secrets()?;
    match spark_mail::engine::config(&account)? {
        AccountConfig::Imap { username, imap, .. } => {
            let typed = rpassword::prompt_password(format!(
                "Password for {} (for Gmail, an app password): ",
                account.email
            ))?;
            // Google shows app passwords in groups of four with spaces.
            let password = match account.kind {
                spark_store::AccountKind::Gmail => typed.split_whitespace().collect(),
                _ => typed.trim().to_owned(),
            };
            let mut session = imap::login(&imap, &username, &password).await?;
            let _ = session.logout().await;
            secrets.set(&password_key(account.id), &password)?;
        }
        AccountConfig::Microsoft { .. } => {
            let engine = Engine::new(Arc::new(Mutex::new(store)), secrets).read_only();
            microsoft_sign_in(&engine, account.id).await?;
        }
    }
    println!("Signed in to {}.", account.email);
    Ok(())
}

/// Microsoft's sign-in ends at an address on the computer the browser runs
/// on, which isn't this one: the user pastes it here, and it's passed on to
/// the sign-in that waits for it.
async fn microsoft_sign_in(engine: &Engine, account_id: i64) -> Result<()> {
    let (tell_port, port) = tokio::sync::oneshot::channel();
    let sign_in = engine.reconnect_microsoft_account(account_id, |address| {
        println!("1. Open this address in a browser on any computer, and sign in:\n\n{address}\n");
        println!(
            "2. The browser ends on a page at localhost that can't open. Copy that \
             page's whole address, paste it here and press Enter:\n"
        );
        let port = redirect_port(address).ok_or("Microsoft's address has no port")?;
        let _ = tell_port.send(port);
        Ok(())
    });
    let pasted = async {
        let Ok(port) = port.await else {
            return std::future::pending().await;
        };
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            match web::pasted_redirect(&line, port) {
                Some(url) => {
                    if let Err(e) = pass_on(&url, port).await {
                        println!("That didn't work: {e}");
                    }
                }
                None if line.trim().is_empty() => {}
                None => println!("That address should start with http://localhost:{port}/"),
            }
        }
        std::future::pending().await
    };
    tokio::select! {
        signed_in = sign_in => {
            signed_in?;
            Ok(())
        }
        never = pasted => never,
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
    use spark_store::{AccountKind, NewAccount};

    use super::*;
    use crate::files::TestDir;

    /// A desktop mailbox at `path` with one IMAP account.
    fn mailbox(path: &Path, email: &str) {
        let _ = std::fs::remove_file(path);
        let config = r#"{"type":"imap","username":"me","imap":{"host":"h","port":993,"security":"tls"},"smtp":{"host":"h","port":465,"security":"tls"}}"#;
        let store = Store::open(path).unwrap();
        store
            .add_account(&NewAccount {
                kind: AccountKind::Imap,
                email,
                name: "Me",
                label: "Me",
                config,
            })
            .unwrap();
    }

    #[test]
    fn importing_again_keeps_only_the_same_accounts_sign_ins() {
        let dir = TestDir::new("import");
        let folders = Folders::open(Some(dir.0.clone())).unwrap();
        let file = dir.0.join("theirs.sqlite");
        assert!(folders.accounts().is_err());
        mailbox(&file, "me@example.com");
        import(&folders, &file, false).unwrap();
        let (_, accounts) = folders.accounts().unwrap();
        assert_eq!(accounts[0].email, "me@example.com");
        let secrets = folders.secrets().unwrap();
        secrets.set(&password_key(accounts[0].id), "x").unwrap();
        assert!(sync::signed_in(&secrets, &accounts[0]));

        assert!(import(&folders, &file, false).is_err(), "there's one here");
        import(&folders, &file, true).unwrap();
        assert!(sync::signed_in(&secrets, &accounts[0]));

        mailbox(&file, "other@example.com");
        import(&folders, &file, true).unwrap();
        let (_, accounts) = folders.accounts().unwrap();
        assert_eq!(accounts[0].email, "other@example.com");
        assert!(!sync::signed_in(&secrets, &accounts[0]));

        let running = files::only_one(&folders.data).unwrap();
        assert!(import(&folders, &file, true).is_err(), "while it runs");
        drop(running);
    }

    #[test]
    fn finds_the_port_microsoft_comes_back_to() {
        let address = "https://login.microsoftonline.com/t/oauth2/v2.0/authorize?client_id=a&redirect_uri=http%3A%2F%2Flocalhost%3A40123&state=x";
        assert_eq!(redirect_port(address), Some(40123));
        assert_eq!(redirect_port("https://example.com/"), None);
    }
}
