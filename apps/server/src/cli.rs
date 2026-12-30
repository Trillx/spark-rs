//! The commands: running the server, and setting it up.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use spark_mail::engine::{client_secret_key, password_key, token_key};
use spark_store::{Account, Store, now_ms};
use tokio::net::TcpListener;

use crate::accounts;
use crate::ai;
use crate::devices::Devices;
use crate::files::{self, Secrets};
use crate::setup;
use crate::sync::{self, Server};
use crate::terminal::Terminal;
use crate::web;

pub const PORT: u16 = 8377;
/// The build's version, as releases number them.
const VERSION: &str = match option_env!("SPARK_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Parser)]
#[command(
    name = "spark-server",
    version = VERSION,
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
    /// Set everything up, step by step: Tailscale, your mail accounts, and
    /// your phone. Run it again to go on where you stopped.
    Setup {
        #[arg(long, default_value_t = PORT)]
        port: u16,
    },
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
    /// Add a mail account.
    Add,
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

pub struct Folders {
    pub data: PathBuf,
    config: PathBuf,
    /// The folder both are in, if it isn't the usual ones.
    pub home: Option<PathBuf>,
}

impl Folders {
    fn open(home: Option<PathBuf>) -> Result<Self> {
        let usual = |dir: Option<PathBuf>| {
            dir.map(|dir| dir.join("spark-server"))
                .ok_or_else(|| anyhow!("Couldn't find your home folder. Use --home."))
        };
        let (data, config) = match &home {
            Some(home) => (home.join("data"), home.join("config")),
            None => (usual(dirs::data_dir())?, usual(dirs::config_dir())?),
        };
        let folders = Self { data, config, home };
        files::private_dir(&folders.data)?;
        files::private_dir(&folders.config)?;
        Ok(folders)
    }

    pub fn mailbox(&self) -> PathBuf {
        self.data.join("mail.sqlite")
    }

    pub fn devices(&self) -> Devices {
        Devices::open(&self.data)
    }

    pub fn secrets(&self) -> Result<Arc<Secrets>> {
        Ok(Arc::new(Secrets::open(&self.data, &self.config)?))
    }

    pub fn accounts(&self) -> Result<(Store, Vec<Account>)> {
        if !self.mailbox().exists() {
            bail!("There are no mail accounts yet. Start with: spark-server setup");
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
    let devices = folders.devices();
    match cli.command {
        Command::Setup { port } => setup::run(&folders, port).await,
        Command::Run { port } => run(&folders, port).await,
        Command::Import { file, replace } => {
            import(&folders, &file, replace)?;
            let secrets = folders.secrets()?;
            for account in folders.accounts()?.1 {
                if !sync::signed_in(&secrets, &account) {
                    println!("Next: spark-server sign-in {}", account.email);
                }
            }
            Ok(())
        }
        Command::Add => accounts::add(&folders, &mut Terminal::open()?).await,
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
            eprintln!(
                "Enter it within 10 minutes, in spark-rs on your phone, or on your computer in \
                 Settings, Your server. It works once."
            );
            Ok(())
        }
        Command::Devices => {
            for device in devices.list()? {
                let what = match (device.computer, &device.push) {
                    (true, _) => "computer",
                    (false, Some(_)) => "notifications on",
                    (false, None) => "notifications off",
                };
                println!("{}  {}  {what}", device.id, device.name);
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
    let syncing = server.clone();
    let mut stop = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        ended = syncing.run() => ended,
        ended = axum::serve(listener, web::app(server)).into_future() => Ok(ended?),
        _ = stop.recv() => Ok(()),
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

/// Starts from a copy of the desktop app's mailbox in `file`.
pub fn import(folders: &Folders, file: &Path, replace: bool) -> Result<()> {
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
        secrets.set(&client_secret_key(id), "")?;
    }
    for left in &sides(&mailbox)[1..] {
        let _ = std::fs::remove_file(left);
    }
    std::fs::rename(&copy, &mailbox)?;
    // The chats name emails of the mailbox that was here.
    ai::forget_chats(&folders.data);
    Ok(())
}

async fn sign_in(folders: &Folders, email: &str) -> Result<()> {
    let account = folders
        .accounts()?
        .1
        .into_iter()
        .find(|a| a.email.eq_ignore_ascii_case(email.trim()))
        .ok_or_else(|| anyhow!("There's no account {email} here. See: spark-server accounts"))?;
    accounts::sign_in(folders, &account, &mut Terminal::open()?).await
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
}
