//! `spark-server setup`: everything between a new install and mail on the
//! user's phone. Running it again skips what's done, so it's also how to go
//! on after stopping halfway, and what the installer runs after an update.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use qrcodegen::{QrCode, QrCodeEcc};
use spark_store::now_ms;
use tokio::time::sleep;

use crate::accounts;
use crate::cli::{Folders, PORT, import};
use crate::devices::{Device, Devices};
use crate::files;
use crate::sync;
use crate::tailnet::{self, Computer, State, output, show, show_as_root};
use crate::terminal::Terminal;

const UNIT: &str = "spark-server.service";
/// How long the server gets to answer after it's started.
const START_WAIT: Duration = Duration::from_secs(15);
/// The first visit to an address waits for its certificate.
const CERTIFICATE_WAIT: Duration = Duration::from_secs(90);

pub async fn run(folders: &Folders, port: u16) -> Result<()> {
    let mut terminal = Terminal::open()?;
    println!(
        "This makes this computer your spark-rs server: it watches your mail, and\n\
         notifies your phone, also while your PC is off. Leave it on.\n\n\
         You can stop with Ctrl+C and run it again later. It goes on where it was."
    );

    title("Step 1 of 4: Tailscale");
    let computer = tailscale(&mut terminal).await?;

    title("Step 2 of 4: Your mail");
    mail(folders, &computer, &mut terminal).await?;

    title("Step 3 of 4: Keep it running");
    let folder = files::whole(folders.home.as_deref())?;
    keep_running(folder.as_deref(), port).await?;
    let address = share(&computer, port).await?;

    title("Step 4 of 4: Your phone");
    phone(&folders.devices(), &address, &mut terminal).await?;

    let me = me();
    println!(
        "\nAll set. The server runs by itself from here on, also after a restart.\n\n\
         \x20 {me} add      another mail account\n\
         \x20 {me} pair     another phone or computer\n\
         \x20 {me} --help   everything else"
    );
    Ok(())
}

fn title(text: &str) {
    println!("\n\x1b[1m{text}\x1b[0m\n");
}

/// How to run this program from a terminal: by its name alone, if that
/// finds it.
pub fn me() -> String {
    let Ok(me) = std::env::current_exe() else {
        return "spark-server".into();
    };
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("spark-server"))
            .find(|file| file.is_file())
    });
    match found.and_then(|file| file.canonicalize().ok()) {
        Some(found) if found == me => "spark-server".into(),
        _ => me.display().to_string(),
    }
}

async fn tailscale(terminal: &mut Terminal) -> Result<Computer> {
    loop {
        match tailnet::state()? {
            State::On(computer) if computer.https => {
                println!("✓ Connected as {}.", computer.short());
                return Ok(computer);
            }
            State::On(_) => {
                println!(
                    "Your tailnet needs HTTPS: phones only allow notifications with it.\n\
                     Open https://login.tailscale.com/admin/dns on any computer, and choose\n\
                     Enable HTTPS near the bottom.\n"
                );
                terminal.ask("Press Enter when it's on.").await?;
            }
            State::Missing => {
                println!(
                    "Tailscale gives this computer an address that only your own devices can\n\
                     open. It's free for personal use, and it isn't installed here yet.\n"
                );
                let now = "Install it now, with Tailscale's own installer?";
                if !terminal.yes(now, true).await? {
                    bail!("Install it from https://tailscale.com/download, then run this again.");
                }
                show(
                    "sh",
                    &["-c", "curl -fsSL https://tailscale.com/install.sh | sh"],
                )?;
            }
            State::Off => {
                println!("Tailscale isn't connected. It shows an address to sign in at.\n");
                if !terminal.yes("Connect it now?", true).await? {
                    bail!("Connect it with `sudo tailscale up`, then run this again.");
                }
                show_as_root("tailscale", &["up"])?;
            }
        }
    }
}

async fn mail(folders: &Folders, computer: &Computer, terminal: &mut Terminal) -> Result<()> {
    if folders.accounts().map_or(0, |(_, accounts)| accounts.len()) == 0 {
        let choices = [
            "Yes: bring its mailbox here, with its accounts and settings",
            "No: add my mail accounts here",
        ];
        let asked = "Do you use spark-rs on a PC already?";
        match terminal.choose(asked, &choices).await? {
            0 => bring_mailbox(folders, computer, terminal).await?,
            _ => add_accounts(folders, terminal).await?,
        }
    }
    let secrets = folders.secrets()?;
    for account in folders.accounts()?.1 {
        while !sync::signed_in(&secrets, &account) {
            println!("\n{} needs you to sign in here too.", account.email);
            let Err(e) = accounts::sign_in(folders, &account, terminal).await else {
                break;
            };
            println!("{e:#}");
            if !terminal.yes("Try again?", true).await? {
                println!("Skipped. It won't notify until you've signed in.");
                break;
            }
        }
    }
    println!();
    for account in folders.accounts()?.1 {
        let signed_in = sync::signed_in(&secrets, &account);
        println!("{} {}", if signed_in { '✓' } else { '✗' }, account.email);
    }
    Ok(())
}

async fn add_accounts(folders: &Folders, terminal: &mut Terminal) -> Result<()> {
    loop {
        println!();
        let added = accounts::add(folders, terminal).await;
        if let Err(e) = &added {
            println!("{e:#}");
        }
        let any = !folders.accounts()?.1.is_empty();
        let more = if added.is_ok() {
            terminal.yes("Add another?", false).await?
        } else {
            terminal.yes("Try again?", true).await?
        };
        if !more && any {
            return Ok(());
        }
        if !more {
            bail!("The server needs at least one mail account. Run this again to add it.");
        }
    }
}

async fn bring_mailbox(
    folders: &Folders,
    computer: &Computer,
    terminal: &mut Terminal,
) -> Result<()> {
    println!(
        "\nOn that PC:\n\n\
         1. Check that Tailscale is connected, and quit spark-rs from its icon near\n\
         \x20  the clock.\n\
         2. Open PowerShell, paste this and press Enter:\n\n\
         tailscale file cp (Get-Item \"$env:LOCALAPPDATA\\dev.sparkrs.desktop\\mail.sqlite*\") {}:\n\n\
         3. When it's done, open spark-rs again. It keeps its own mailbox.\n",
        computer.short()
    );
    let arrived = folders.data.join("arrived");
    loop {
        terminal
            .ask("Press Enter here once PowerShell is done.")
            .await?;
        files::private_dir(&arrived)?;
        for old in mailboxes(&arrived)? {
            fs::remove_file(old)?;
        }
        if let Err(e) = tailnet::take_files(&arrived) {
            println!("{e:#}");
            continue;
        }
        let files = mailboxes(&arrived)?;
        let mailbox = arrived.join("mail.sqlite");
        let done = if files.is_empty() {
            println!("Nothing has arrived yet. Did PowerShell show an error?");
            false
        } else if !files.contains(&mailbox) || files.iter().any(|file| numbered(file)) {
            // Sent twice: whose latest changes are whose can't be told.
            println!("Parts of more than one copy arrived. Please send it once more.");
            false
        } else {
            println!("Checking it and bringing it in. A big mailbox takes a few minutes…");
            // Nothing's here but maybe an empty one, from an account that
            // wasn't added after all.
            match import(folders, &mailbox, true) {
                Ok(()) => true,
                Err(e) => {
                    println!(
                        "{e:#}\n\
                         Was spark-rs still open on the PC? Quit it, and send the mailbox once more."
                    );
                    false
                }
            }
        };
        for file in files {
            fs::remove_file(file)?;
        }
        // It stays if other files were waiting too.
        if done {
            if fs::remove_dir(&arrived).is_err() {
                println!("Other files sent here are in {}", arrived.display());
            }
            println!("✓ The mailbox is here.");
            return Ok(());
        }
    }
}

/// The files of a mailbox in `dir`, however often it was sent.
fn mailboxes(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for file in fs::read_dir(dir)? {
        let path = file?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("mail") && name.contains(".sqlite") {
            found.push(path);
        }
    }
    Ok(found)
}

/// Whether Tailscale gave `file` a number, as one of its name was waiting.
fn numbered(file: &Path) -> bool {
    file.file_name()
        .is_some_and(|name| name.to_string_lossy().contains('('))
}

/// Has systemd run the server, now and whenever this computer is on.
async fn keep_running(home: Option<&Path>, port: u16) -> Result<()> {
    let systemctl = |args: &[&str]| output("systemctl", &[&["--user"], args].concat());
    let user = tailnet::user_name()?;
    let lingers = || {
        output(
            "loginctl",
            &["show-user", &user, "--property=Linger", "--value"],
        )
        .is_ok_and(|linger| linger == "yes")
    };
    if !lingers() {
        println!("So it runs while you're signed out too, this may ask for your password.");
        if output("loginctl", &["enable-linger", &user]).is_err() || !lingers() {
            show_as_root("loginctl", &["enable-linger", &user])?;
        }
    }
    let running = systemctl(&["is-active", UNIT]).is_ok();
    if !running && answers(port).await.is_some() {
        bail!(
            "Port {port} is in use. If that's spark-server, started by hand, stop it and run \
             this again. If not, choose another port: {} setup --port {}",
            me(),
            port + 1
        );
    }
    let program = std::env::current_exe()?;
    let file = dirs::config_dir()
        .context("Couldn't find your home folder")?
        .join("systemd/user")
        .join(UNIT);
    fs::create_dir_all(file.parent().expect("it's in a folder"))?;
    fs::write(&file, unit(&program, home, port)?)
        .with_context(|| format!("Couldn't write {}", file.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT])?;
    systemctl(&["restart", UNIT])?;
    let started = Instant::now();
    while answers(port).await != Some(true) {
        if started.elapsed() > START_WAIT {
            bail!(
                "The server didn't start. See why with: journalctl --user -u {UNIT} -n 20\n\
                 Then run this again."
            );
        }
        sleep(Duration::from_millis(300)).await;
    }
    println!("✓ The server is running, and starts with this computer.");
    Ok(())
}

/// Whether what answers at `port` is the server. `None` if nothing does.
async fn answers(port: u16) -> Option<bool> {
    asks_to_pair(&format!("http://127.0.0.1:{port}"), Duration::from_secs(5))
        .await
        .ok()
}

/// Whether the server is at `address`: it asks strangers to pair.
async fn asks_to_pair(address: &str, wait: Duration) -> reqwest::Result<bool> {
    let client = reqwest::Client::builder().timeout(wait).build()?;
    let answer = client.get(format!("{address}/api/state")).send().await?;
    Ok(answer.status() == reqwest::StatusCode::UNAUTHORIZED)
}

fn unit(program: &Path, home: Option<&Path>, port: u16) -> Result<String> {
    let mut command = quoted(program)?;
    if let Some(home) = home {
        command += &format!(" --home {}", quoted(home)?);
    }
    command += " run";
    if port != PORT {
        command += &format!(" --port {port}");
    }
    Ok(format!(
        "# Written by `spark-server setup`.\n\
         [Unit]\n\
         Description=spark-rs server\n\n\
         [Service]\n\
         ExecStart={command}\n\
         Restart=always\n\
         RestartSec=5\n\
         UMask=0077\n\
         NoNewPrivileges=yes\n\n\
         [Install]\n\
         WantedBy=default.target\n"
    ))
}

/// A path as systemd reads it in a command.
fn quoted(path: &Path) -> Result<String> {
    let path = path.to_str().context("That folder's name isn't text")?;
    let path = path
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    Ok(format!("\"{path}\""))
}

/// Puts the server on the user's own devices, and returns its address there.
async fn share(computer: &Computer, port: u16) -> Result<String> {
    let https = tailnet::share(port)?;
    let address = match https {
        443 => format!("https://{}", computer.name),
        _ => format!("https://{}:{https}", computer.name),
    };
    println!("Getting a certificate for its address…");
    match asks_to_pair(&address, CERTIFICATE_WAIT).await {
        Ok(true) => println!("✓ Your devices, and only yours, can open it at {address}"),
        // The phone may do better: this computer may not know tailnet names.
        _ => println!(
            "It's at {address}\n\
             This computer couldn't open that itself. If your phone can't either, wait a few\n\
             minutes: new addresses take a while sometimes."
        ),
    }
    Ok(address)
}

async fn phone(devices: &Devices, address: &str, terminal: &mut Terminal) -> Result<()> {
    let paired = devices.list()?;
    for device in &paired {
        println!("✓ {} is paired.", device.name);
    }
    if !paired.is_empty() && !terminal.yes("Pair another one?", false).await? {
        return Ok(());
    }
    println!(
        "1. Install Tailscale on your phone, and sign in with the account you use here.\n\
         2. Point the phone's camera at this, or open {address}\n\n{}\n\
         3. On an iPhone or iPad: tap Share, then Add to Home Screen, and open spark-rs\n\
         \x20  from there.",
        qr(address)?
    );
    let device = pair(devices, &paired).await?;
    println!("✓ {} is in.\n\n5. Tap Turn on notifications.", device.name);
    let on = |device: &Device| device.push.is_some();
    while !devices.list()?.iter().any(|d| d.id == device.id && on(d)) {
        sleep(Duration::from_secs(1)).await;
    }
    println!(
        "✓ {} gets notifications. Send a test from there.",
        device.name
    );
    Ok(())
}

/// Shows a pairing code, and another when it runs out, until a device that
/// isn't among `known` is let in.
async fn pair(devices: &Devices, known: &[Device]) -> Result<Device> {
    let known: HashSet<u32> = known.iter().map(|d| d.id).collect();
    let new = || -> Result<Option<Device>> {
        let mut devices = devices.list()?.into_iter();
        Ok(devices.find(|d| !known.contains(&d.id)))
    };
    let mut step = "4. Enter this code";
    loop {
        println!("{step}: \x1b[1m{}\x1b[0m\n", devices.new_code(now_ms())?);
        println!(
            "Waiting for your phone. To do this later, press Ctrl+C: the server keeps running."
        );
        while devices.code_works(now_ms())? {
            sleep(Duration::from_secs(1)).await;
        }
        // A code is used up just before its device is let in.
        sleep(Duration::from_secs(1)).await;
        if let Some(device) = new()? {
            return Ok(device);
        }
        step = "That code doesn't work anymore. Enter this one";
    }
}

/// `text` as a QR code, two rows to a line. Black on white whatever the
/// terminal's colors are, as cameras want.
fn qr(text: &str) -> Result<String> {
    const EDGE: i32 = 2;
    let code = QrCode::encode_text(text, QrCodeEcc::Low).context("The address is too long")?;
    let mut lines = String::new();
    for y in (-EDGE..code.size() + EDGE).step_by(2) {
        lines += "   \x1b[38;5;16;48;5;231m";
        for x in -EDGE..code.size() + EDGE {
            lines.push(match (code.get_module(x, y), code.get_module(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        lines += "\x1b[0m\n";
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_runs_this_program_as_it_was_set_up() {
        let plain = unit(Path::new("/home/me/.local/bin/spark-server"), None, PORT).unwrap();
        assert!(plain.contains("\nExecStart=\"/home/me/.local/bin/spark-server\" run\n"));
        let own = unit(Path::new("/a b/s"), Some(Path::new("/100%/$x")), 8400).unwrap();
        assert!(own.contains("\nExecStart=\"/a b/s\" --home \"/100%%/$$x\" run --port 8400\n"));
    }

    #[test]
    fn a_mailbox_sent_twice_is_told_from_one() {
        let dir = files::TestDir::new("arrived");
        for name in ["mail.sqlite", "mail.sqlite-wal", "photo.jpg"] {
            fs::write(dir.0.join(name), "").unwrap();
        }
        let files = mailboxes(&dir.0).unwrap();
        assert_eq!(files.len(), 2);
        assert!(!files.iter().any(|file| numbered(file)));
        fs::write(dir.0.join("mail (1).sqlite"), "").unwrap();
        assert!(mailboxes(&dir.0).unwrap().iter().any(|f| numbered(f)));
    }

    #[test]
    fn a_qr_code_is_square_with_its_edge() {
        let code = qr("https://server.tail1234.ts.net:8446").unwrap();
        let lines: Vec<&str> = code.lines().collect();
        let width = lines[0].chars().filter(|c| " ▀▄█".contains(*c)).count() - 3;
        assert!(lines.len() * 2 - width <= 1, "{width} by {}", lines.len());
    }
}
