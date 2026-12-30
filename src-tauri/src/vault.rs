use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Result};
use parking_lot::Mutex;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

use crate::settings::write_atomic;

/// Stream keys and account tokens, encrypted for the current windows user.
pub struct Vault {
    file: PathBuf,
    secrets: Mutex<BTreeMap<String, String>>,
}

pub fn stream_key(channel: &str) -> String {
    format!("stream:{channel}")
}

pub fn chat_address(channel: &str) -> String {
    format!("chat:{channel}")
}

impl Vault {
    pub fn open(file: PathBuf) -> Self {
        let secrets = match fs::read(&file) {
            Ok(bytes) => decrypt(&bytes).and_then(|plain| Ok(serde_json::from_slice(&plain)?)).unwrap_or_else(|e| {
                log::error!("saved accounts could not be read, they have to be connected again: {e:#}");
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Self { file, secrets: Mutex::new(secrets) }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.secrets.lock().get(name).cloned()
    }

    pub fn has(&self, name: &str) -> bool {
        self.secrets.lock().contains_key(name)
    }

    pub fn set(&self, name: &str, secret: &str) -> Result<()> {
        self.change(|secrets| drop(secrets.insert(name.into(), secret.into())))
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        self.change(|secrets| drop(secrets.remove(name)))
    }

    pub fn retain(&self, keep: impl Fn(&str) -> bool) -> Result<()> {
        if self.secrets.lock().keys().all(|name| keep(name)) {
            return Ok(());
        }
        self.change(|secrets| secrets.retain(|name, _| keep(name)))
    }

    fn change(&self, change: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<()> {
        let mut secrets = self.secrets.lock();
        let mut next = secrets.clone();
        change(&mut next);
        write_atomic(&self.file, &encrypt(&serde_json::to_vec(&next)?)?)?;
        *secrets = next;
        Ok(())
    }
}

fn encrypt(plain: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(&blob(plain), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        take(out)
    }
}

fn decrypt(secret: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(&blob(secret), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        take(out)
    }
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr() as *mut u8 }
}

unsafe fn take(blob: CRYPT_INTEGER_BLOB) -> Result<Vec<u8>> {
    if blob.pbData.is_null() {
        bail!("windows returned nothing");
    }
    let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
    LocalFree(Some(HLOCAL(blob.pbData as _)));
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_survive_a_restart_and_are_not_readable_on_disk() {
        let file = std::env::temp_dir().join(format!("sawthat-vault-{}.dat", std::process::id()));
        let vault = Vault::open(file.clone());
        vault.set("stream:a", "live_secret").unwrap();
        vault.set("stream:b", "other").unwrap();
        vault.retain(|name| name != "stream:b").unwrap();

        let raw = fs::read(&file).unwrap();
        assert!(!raw.windows(11).any(|w| w == b"live_secret"));
        let again = Vault::open(file.clone());
        assert_eq!(again.get("stream:a").as_deref(), Some("live_secret"));
        assert!(!again.has("stream:b"));
        let _ = fs::remove_file(file);
    }
}
