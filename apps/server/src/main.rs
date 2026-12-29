//! spark-server: spark-rs on a computer that's always on. It keeps a copy of
//! the user's mailbox and notifies their phones of new mail.

#[cfg(unix)]
mod cli;
#[cfg(unix)]
mod devices;
#[cfg(unix)]
mod files;
#[cfg(unix)]
mod push;
#[cfg(unix)]
mod sync;
#[cfg(unix)]
mod web;

#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    cli::main()
}

/// Built so `cargo --workspace` works on Windows too. Its files are private
/// through Unix permissions, so there it does nothing.
#[cfg(not(unix))]
fn main() {
    eprintln!("spark-server runs on Linux.");
    std::process::exit(1);
}
