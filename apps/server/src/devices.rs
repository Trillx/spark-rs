//! The phones and computers that may open the server. Each is let in once
//! with a pairing code (`spark-server pair`) and then holds a token of its
//! own, of which only a hash is kept here.

use std::path::Path;

use anyhow::{Result, anyhow, bail};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::files::JsonFile;
use crate::push::Subscription;

/// No 0/O, 1/I/L or U/V to mix up.
const LETTERS: &[u8; 30] = b"23456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LETTERS: usize = 8;
const CODE_LASTS_MS: i64 = 10 * 60 * 1000;
/// Wrong tries before a code stops working.
const CODE_TRIES: u32 = 5;
const NAME_CHARS: usize = 40;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Device {
    pub id: u32,
    pub name: String,
    /// Unix ms.
    pub added: i64,
    token: String,
    /// Set while it wants notifications.
    pub push: Option<Subscription>,
    /// It has a mailbox of its own: it's the desktop app.
    #[serde(default)]
    pub computer: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Paired {
    /// The last id given out: one is never given again.
    last: u32,
    devices: Vec<Device>,
}

#[derive(Serialize, Deserialize)]
struct Code {
    hash: String,
    until: i64,
    tries: u32,
}

pub struct Devices {
    paired: JsonFile,
    code: JsonFile,
}

impl Devices {
    pub fn open(data: &Path) -> Self {
        Self {
            paired: JsonFile::new(data.join("devices.json")),
            code: JsonFile::new(data.join("pairing.json")),
        }
    }

    pub fn list(&self) -> Result<Vec<Device>> {
        Ok(self.paired.read::<Paired>()?.devices)
    }

    /// A new pairing code, in place of the last one: good for one device,
    /// for ten minutes.
    pub fn new_code(&self, now: i64) -> Result<String> {
        let mut code = String::new();
        while code.len() < CODE_LETTERS {
            let mut byte = [0];
            aws_lc_rs::rand::fill(&mut byte).map_err(|_| anyhow!("no random numbers"))?;
            // The last few bytes would make some letters likelier.
            if byte[0] < 240 {
                code.push(char::from(LETTERS[usize::from(byte[0]) % LETTERS.len()]));
            }
        }
        self.code.update(|saved: &mut Option<Code>| {
            *saved = Some(Code {
                hash: hash(&code),
                until: now + CODE_LASTS_MS,
                tries: 0,
            });
        })?;
        Ok(format!("{}-{}", &code[..4], &code[4..]))
    }

    /// Whether the last code given out can still let a device in.
    pub fn code_works(&self, now: i64) -> Result<bool> {
        let code: Option<Code> = self.code.read()?;
        Ok(code.is_some_and(|code| now < code.until))
    }

    /// Lets a device in with a pairing code, which is used up. Returns what
    /// it signs in with from then on.
    pub fn pair(&self, code: &str, name: &str, now: i64) -> Result<String> {
        let typed: String = code
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let right = self.code.update(|saved: &mut Option<Code>| {
            let Some(waiting) = saved else {
                return false;
            };
            let right = now < waiting.until && same(&hash(&typed), &waiting.hash);
            waiting.tries += 1;
            if right || waiting.tries >= CODE_TRIES || now >= waiting.until {
                *saved = None;
            }
            right
        })?;
        if !right {
            bail!(
                "That code is wrong or has expired. Get a new one on your phone (Settings, Connect \
                 another device) or on your server (spark-server pair)."
            );
        }
        let mut token = [0; 32];
        aws_lc_rs::rand::fill(&mut token).map_err(|_| anyhow!("no random numbers"))?;
        let token = URL_SAFE_NO_PAD.encode(token);
        let name: String = name.trim().chars().take(NAME_CHARS).collect();
        let id = self.paired.update(|paired: &mut Paired| {
            paired.last += 1;
            paired.devices.push(Device {
                id: paired.last,
                name: if name.is_empty() {
                    "Device".into()
                } else {
                    name
                },
                added: now,
                token: hash(&token),
                push: None,
                computer: false,
            });
            paired.last
        })?;
        Ok(format!("{id}.{token}"))
    }

    /// The device that signs in with `credential`, if it's still let in.
    pub fn signed_in(&self, credential: &str) -> Result<Option<Device>> {
        let Some((id, token)) = credential.split_once('.') else {
            return Ok(None);
        };
        let token = hash(token);
        Ok(self
            .list()?
            .into_iter()
            .find(|d| id.parse() == Ok(d.id) && same(&d.token, &token)))
    }

    /// Turns notifications to device `id` on, or off with `None`.
    pub fn set_push(&self, id: u32, push: Option<Subscription>) -> Result<()> {
        self.paired.update(|paired: &mut Paired| {
            for device in &mut paired.devices {
                if device.id == id {
                    device.push = push.clone();
                } else if push.is_some() && device.push == push {
                    // The same browser, paired again: it would get each twice.
                    device.push = None;
                }
            }
        })
    }

    pub fn is_computer(&self, id: u32) -> Result<()> {
        self.paired.update(|paired: &mut Paired| {
            let mut devices = paired.devices.iter_mut();
            if let Some(device) = devices.find(|d| d.id == id) {
                device.computer = true;
            }
        })
    }

    /// Stops notifications to `subscription`, which its push service says is
    /// gone, unless the device made a new one meanwhile.
    pub fn push_gone(&self, subscription: &Subscription) -> Result<()> {
        self.paired.update(|paired: &mut Paired| {
            for device in &mut paired.devices {
                if device.push.as_ref() == Some(subscription) {
                    device.push = None;
                }
            }
        })
    }

    /// Locks device `id` out. False if there's none.
    pub fn remove(&self, id: u32) -> Result<bool> {
        self.paired.update(|paired: &mut Paired| {
            let before = paired.devices.len();
            paired.devices.retain(|d| d.id != id);
            paired.devices.len() < before
        })
    }
}

fn hash(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, text.as_bytes()))
}

fn same(a: &str, b: &str) -> bool {
    verify_slices_are_equal(a.as_bytes(), b.as_bytes()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::TestDir;
    use crate::push::tests::subscription;

    #[test]
    fn a_code_lets_one_device_in() {
        let dir = TestDir::new("pair");
        let devices = Devices::open(&dir.0);
        let code = devices.new_code(0).unwrap();
        let credential = devices
            .pair(&code.to_lowercase().replace('-', " "), " My phone ", 1)
            .unwrap();
        let device = devices.signed_in(&credential).unwrap().unwrap();
        assert_eq!(device.name, "My phone");
        assert!(devices.pair(&code, "Another", 2).is_err(), "used up");

        for wrong in [
            "",
            "1",
            "1.",
            "1.x",
            "2.x",
            &format!("2{}", &credential[1..]),
        ] {
            assert!(devices.signed_in(wrong).unwrap().is_none(), "{wrong}");
        }
        let saved = std::fs::read_to_string(dir.0.join("devices.json")).unwrap();
        assert!(!saved.contains(credential.split_once('.').unwrap().1));

        assert!(devices.remove(device.id).unwrap());
        assert!(devices.signed_in(&credential).unwrap().is_none());
    }

    #[test]
    fn a_code_runs_out_with_time_and_wrong_tries() {
        let dir = TestDir::new("code");
        let devices = Devices::open(&dir.0);
        assert!(devices.pair("", "x", 0).is_err(), "no code yet");
        let code = devices.new_code(0).unwrap();
        assert!(devices.pair(&code, "x", CODE_LASTS_MS).is_err());

        let code = devices.new_code(0).unwrap();
        for _ in 0..CODE_TRIES - 1 {
            assert!(devices.pair("WRONG", "x", 1).is_err());
        }
        devices.pair(&code, "x", 1).unwrap();

        let code = devices.new_code(0).unwrap();
        for _ in 0..CODE_TRIES {
            assert!(devices.pair("WRONG", "x", 1).is_err());
        }
        assert!(devices.pair(&code, "x", 1).is_err(), "too many tries");
        assert_eq!(devices.list().unwrap().len(), 1);
    }

    #[test]
    fn a_browser_paired_twice_is_told_once() {
        let dir = TestDir::new("twice");
        let devices = Devices::open(&dir.0);
        for _ in 0..2 {
            let code = devices.new_code(0).unwrap();
            devices.pair(&code, "Phone", 1).unwrap();
        }
        let push = subscription("https://web.push.apple.com/a");
        devices.set_push(1, Some(push.clone())).unwrap();
        devices.set_push(2, Some(push.clone())).unwrap();
        let on = |devices: &Devices| -> Vec<u32> {
            let list = devices.list().unwrap();
            list.iter()
                .filter(|d| d.push.is_some())
                .map(|d| d.id)
                .collect()
        };
        assert_eq!(on(&devices), [2]);
        devices
            .push_gone(&subscription("https://web.push.apple.com/b"))
            .unwrap();
        assert_eq!(on(&devices), [2]);
        devices.push_gone(&push).unwrap();
        assert!(on(&devices).is_empty());
    }
}
