//! spark-server: spark-rs on a computer that's always on. It keeps a copy of
//! the user's mailbox and notifies their phones of new mail.

#[cfg(unix)]
mod accounts;
#[cfg(unix)]
mod ai;
#[cfg(unix)]
mod alerts;
#[cfg(unix)]
mod brief;
#[cfg(unix)]
mod calendar;
#[cfg(unix)]
mod cli;
#[cfg(unix)]
mod connections;
#[cfg(unix)]
mod devices;
#[cfg(unix)]
mod files;
#[cfg(unix)]
mod mail;
#[cfg(unix)]
mod push;
#[cfg(unix)]
mod quiet;
#[cfg(unix)]
mod reminders;
#[cfg(unix)]
mod senders;
#[cfg(unix)]
mod setup;
#[cfg(unix)]
mod shared;
#[cfg(unix)]
mod sync;
#[cfg(unix)]
mod tailnet;
#[cfg(unix)]
mod terminal;
#[cfg(unix)]
mod web;
#[cfg(unix)]
mod write;
#[cfg(unix)]
mod writing;
#[cfg(unix)]
mod zone;

#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    // One started by the AI Assistant to read a file.
    let args: Vec<String> = std::env::args().collect();
    if spark_assistant::reader::requested(&args) {
        return Ok(spark_assistant::reader::serve()?);
    }
    cli::main()
}

/// Built so `cargo --workspace` works on Windows too. Its files are private
/// through Unix permissions, so there it does nothing.
#[cfg(not(unix))]
fn main() {
    eprintln!("spark-server runs on Linux.");
    std::process::exit(1);
}
