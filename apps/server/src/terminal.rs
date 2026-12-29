//! Questions in the terminal, for `setup`, `add` and `sign-in`.

use std::fs::File;
use std::io::{IsTerminal, Read, Write};
use std::os::fd::AsFd;

use anyhow::{Result, bail};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

pub struct Terminal {
    typed: File,
    /// Read, but not asked for yet.
    rest: Vec<u8>,
}

impl Terminal {
    pub fn open() -> Result<Self> {
        let stdin = std::io::stdin();
        if !stdin.is_terminal() {
            bail!("Run this in a terminal: it asks questions.");
        }
        Ok(Self {
            typed: File::from(stdin.as_fd().try_clone_to_owned()?),
            rest: Vec::new(),
        })
    }

    /// The next line. Nothing is taken from the terminal until there is one,
    /// so giving up on the wait loses nothing, unlike with tokio's stdin:
    /// that would still swallow the answer to the next question.
    pub async fn line(&mut self) -> Result<String> {
        loop {
            if let Some(end) = self.rest.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.rest.drain(..=end).collect();
                return Ok(String::from_utf8_lossy(&line).trim().to_owned());
            }
            let typed = self.typed.try_clone()?;
            // SAFETY: the file owns its descriptor, and moves in with it.
            let typed = unsafe { AsyncFd::register_with_interest(typed, Interest::READABLE) }
                .map_err(std::io::Error::from)?;
            typed.readable().await?.retain_ready();
            let mut some = [0; 4096];
            let n = (&self.typed).read(&mut some)?;
            if n == 0 {
                bail!("Stopped.");
            }
            self.rest.extend_from_slice(&some[..n]);
        }
    }

    pub async fn ask(&mut self, question: &str) -> Result<String> {
        print!("{question} ");
        std::io::stdout().flush()?;
        self.line().await
    }

    /// Asks until there's an answer.
    pub async fn need(&mut self, question: &str) -> Result<String> {
        loop {
            let answer = self.ask(question).await?;
            if !answer.is_empty() {
                return Ok(answer);
            }
        }
    }

    /// As `ask`, with what Enter alone means.
    pub async fn or(&mut self, question: &str, usual: &str) -> Result<String> {
        let answer = self.ask(&format!("{question} [{usual}]")).await?;
        Ok(if answer.is_empty() {
            usual.to_owned()
        } else {
            answer
        })
    }

    pub async fn yes(&mut self, question: &str, usual: bool) -> Result<bool> {
        let hint = if usual { "Y/n" } else { "y/N" };
        loop {
            let answer = self.ask(&format!("{question} [{hint}]")).await?;
            match answer.to_lowercase().as_str() {
                "" => return Ok(usual),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => {}
            }
        }
    }

    /// Which of `choices` it is, from 0.
    pub async fn choose(&mut self, question: &str, choices: &[&str]) -> Result<usize> {
        println!("{question}\n");
        for (i, choice) in choices.iter().enumerate() {
            println!("  {}  {choice}", i + 1);
        }
        println!();
        loop {
            let answer = self.need(&format!("1 to {}:", choices.len())).await?;
            match answer.parse::<usize>() {
                Ok(n) if (1..=choices.len()).contains(&n) => return Ok(n - 1),
                _ => {}
            }
        }
    }

    /// A password, which isn't shown as it's typed.
    pub fn password(&self, question: &str) -> Result<String> {
        Ok(rpassword::prompt_password(format!("{question} "))?)
    }
}
