//! The server's own files: small JSON files both the running server and the
//! commands beside it (`spark-server pair`) read and change, and the saved
//! sign-ins, encrypted.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use aws_lc_rs::aead::{AES_256_GCM, Aad, Nonce, RandomizedNonceKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde::de::DeserializeOwned;

const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;

/// Makes `dir`, which only the user can look into.
pub fn private_dir(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("Couldn't create {}", dir.display()))
}

/// `dir` as it's called from anywhere.
pub fn whole(dir: Option<&Path>) -> Result<Option<PathBuf>> {
    Ok(dir.map(std::path::absolute).transpose()?)
}

/// Writes `bytes` to a file only the user can read, all or nothing.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension("tmp");
    // One left by a crash may be anyone's to read.
    let _ = fs::remove_file(&temp);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temp, path)?;
    Ok(())
}

/// A JSON file. A missing one reads as the default.
#[derive(Clone)]
pub struct JsonFile(PathBuf);

impl JsonFile {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn read<T: DeserializeOwned + Default>(&self) -> Result<T> {
        match fs::read(&self.0) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .with_context(|| format!("{} is damaged", self.0.display())),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(e).with_context(|| format!("Couldn't read {}", self.0.display())),
        }
    }

    /// Reads, changes and writes it with no one else between: other threads
    /// and other processes wait.
    pub fn update<T, R>(&self, change: impl FnOnce(&mut T) -> R) -> Result<R>
    where
        T: DeserializeOwned + Serialize + Default,
    {
        let _lock = lock(&self.0.with_extension("lock"))?;
        let mut value: T = self.read()?;
        let result = change(&mut value);
        write_private(&self.0, &serde_json::to_vec_pretty(&value)?)
            .with_context(|| format!("Couldn't save {}", self.0.display()))?;
        Ok(result)
    }
}

fn open_lock(path: &Path) -> Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("Couldn't open {}", path.display()))
}

fn lock(path: &Path) -> Result<File> {
    let file = open_lock(path)?;
    file.lock()?;
    Ok(file)
}

/// Held while the server runs, or while a command swaps its mailbox: `None`
/// if someone else has it.
pub fn only_one(dir: &Path) -> Result<Option<File>> {
    let file = open_lock(&dir.join("server.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Mail passwords, Microsoft sign-ins and the push key, each encrypted with
/// a key kept apart from them, in the config folder: a copy of the data
/// folder alone, such as a backup, doesn't give them away. Linux's kernel
/// keyring, which the desktop app uses, forgets them when the computer
/// restarts.
pub struct Secrets {
    file: JsonFile,
    key: RandomizedNonceKey,
}

impl Secrets {
    pub fn open(data: &Path, config: &Path) -> Result<Self> {
        let path = config.join("key");
        let _lock = lock(&config.join("key.lock"))?;
        let key = match fs::read(&path) {
            Ok(key) => key,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let mut key = vec![0; KEY_BYTES];
                aws_lc_rs::rand::fill(&mut key).map_err(|_| anyhow!("no random numbers"))?;
                write_private(&path, &key)
                    .with_context(|| format!("Couldn't save {}", path.display()))?;
                key
            }
            Err(e) => return Err(e).with_context(|| format!("Couldn't read {}", path.display())),
        };
        let key = RandomizedNonceKey::new(&AES_256_GCM, &key)
            .map_err(|_| anyhow!("{} is damaged", path.display()))?;
        Ok(Self {
            file: JsonFile::new(data.join("secrets.json")),
            key,
        })
    }

    pub fn get(&self, name: &str) -> Result<Option<String>> {
        let saved: BTreeMap<String, String> = self.file.read()?;
        let Some(saved) = saved.get(name) else {
            return Ok(None);
        };
        let damaged = || anyhow!("A saved sign-in can't be read. Sign in again.");
        let mut bytes = STANDARD.decode(saved).map_err(|_| damaged())?;
        if bytes.len() < NONCE_BYTES {
            bail!(damaged());
        }
        let mut sealed = bytes.split_off(NONCE_BYTES);
        let nonce = Nonce::try_assume_unique_for_key(&bytes).map_err(|_| damaged())?;
        // Its name is part of it, so one can't pass for another.
        let open = self
            .key
            .open_in_place(nonce, Aad::from(name.as_bytes()), &mut sealed)
            .map_err(|_| damaged())?;
        Ok(Some(
            String::from_utf8(open.to_vec()).map_err(|_| damaged())?,
        ))
    }

    /// An empty value deletes.
    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        let mut sealed = value.as_bytes().to_vec();
        let nonce = self
            .key
            .seal_in_place_append_tag(Aad::from(name.as_bytes()), &mut sealed)
            .map_err(|_| anyhow!("Couldn't encrypt a sign-in"))?;
        let mut bytes = nonce.as_ref().to_vec();
        bytes.extend(sealed);
        self.file.update(|saved: &mut BTreeMap<String, String>| {
            if value.is_empty() {
                saved.remove(name);
            } else {
                saved.insert(name.to_owned(), STANDARD.encode(bytes));
            }
        })
    }
}

impl spark_mail::Secrets for Secrets {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        Secrets::get(self, name).map_err(|e| format!("{e:#}"))
    }

    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        Secrets::set(self, name, value).map_err(|e| format!("{e:#}"))
    }
}

/// A folder of its own for a test, taken away after it.
#[cfg(test)]
pub struct TestDir(pub PathBuf);

#[cfg(test)]
impl TestDir {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spark-server-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        private_dir(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn sign_ins_are_encrypted_and_last() {
        let dir = TestDir::new("secrets");
        let config = dir.0.join("config");
        private_dir(&config).unwrap();
        let secrets = Secrets::open(&dir.0, &config).unwrap();
        assert_eq!(secrets.get("a").unwrap(), None);
        secrets.set("a", "hunter2").unwrap();
        secrets.set("b", "swordfish").unwrap();

        let path = dir.0.join("secrets.json");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("hunter2") && !saved.contains(&STANDARD.encode("hunter2")));
        for file in [&path, &config.join("key")] {
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        // After a restart too, but not with another key.
        let again = Secrets::open(&dir.0, &config).unwrap();
        assert_eq!(again.get("a").unwrap().as_deref(), Some("hunter2"));
        again.set("a", "").unwrap();
        assert_eq!(again.get("a").unwrap(), None);
        fs::remove_file(config.join("key")).unwrap();
        let other = Secrets::open(&dir.0, &config).unwrap();
        assert!(other.get("b").is_err());
    }

    #[test]
    fn a_saved_sign_in_cant_pass_for_another() {
        let dir = TestDir::new("swap");
        let secrets = Secrets::open(&dir.0, &dir.0).unwrap();
        secrets.set("a", "hunter2").unwrap();
        let file = JsonFile::new(dir.0.join("secrets.json"));
        file.update(|saved: &mut BTreeMap<String, String>| {
            let a = saved["a"].clone();
            saved.insert("b".into(), a);
        })
        .unwrap();
        assert!(secrets.get("b").is_err());
    }

    #[test]
    fn changes_at_once_all_count() {
        let dir = TestDir::new("json");
        let file = JsonFile::new(dir.0.join("n.json"));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..20 {
                        file.update(|n: &mut u32| *n += 1).unwrap();
                    }
                });
            }
        });
        assert_eq!(file.read::<u32>().unwrap(), 160);
    }

    #[test]
    fn only_one_server_runs() {
        let dir = TestDir::new("lock");
        let first = only_one(&dir.0).unwrap();
        assert!(first.is_some());
        assert!(only_one(&dir.0).unwrap().is_none());
        drop(first);
        assert!(only_one(&dir.0).unwrap().is_some());
    }
}
