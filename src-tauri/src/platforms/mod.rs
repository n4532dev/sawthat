pub mod twitch;
pub mod youtube;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use anyhow::{anyhow, bail, Result};
use parking_lot::Mutex;
use reqwest::blocking::Client;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::controller::Shared;
use crate::engine::live::Destination;
use crate::oauth::{self, Login, SignedOut, Token};
use crate::settings::{Channel, Category, Info, Picture, Platform, Streaming};
use crate::uploads::transfer;
use crate::vault::{self, Vault};

#[derive(Debug)]
pub struct Refused {
    pub status: StatusCode,
    pub reason: String,
    message: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self.reason.as_str() {
            "liveStreamingNotEnabled" => "live streaming is not turned on for this channel yet, youtube takes a day to allow it",
            "quotaExceeded" | "dailyLimitExceeded" => "sawthat has used up what youtube allows for today",
            _ if self.status == StatusCode::UNAUTHORIZED => "the account has to be connected again",
            _ if self.message.is_empty() => "the request was refused",
            _ => &self.message,
        })
    }
}

impl std::error::Error for Refused {}

impl Refused {
    fn read(status: StatusCode, body: &str) -> Self {
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let error = &body["error"];
        let message = error["message"].as_str().or(body["message"].as_str()).unwrap_or_default();
        Self { status, reason: error["errors"][0]["reason"].as_str().unwrap_or_default().into(), message: message.to_lowercase() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    checked: i64,
}

impl Profile {
    fn new(id: String, name: String) -> Self {
        Self { id, name, checked: chrono::Utc::now().timestamp() }
    }
}

#[derive(Serialize)]
pub struct State {
    platform: Platform,
    available: bool,
    name: Option<String>,
}

pub struct Account {
    login: Login,
    address: String,
    vault: Arc<Vault>,
    client: Client,
    token: Mutex<Option<Token>>,
    connecting: Mutex<Option<Arc<AtomicBool>>>,
}

impl Account {
    fn new(login: Login, address: &str, vault: Arc<Vault>, client: Client) -> Self {
        Self { login, address: address.into(), vault, client, token: Mutex::default(), connecting: Mutex::default() }
    }

    fn profile_name(&self) -> String {
        format!("{}:profile", self.login.vault_name())
    }

    pub fn profile(&self) -> Result<Profile> {
        let saved = self.vault.get(&self.profile_name()).ok_or_else(|| anyhow!("{} is not connected", self.login.label()))?;
        Ok(serde_json::from_str(&saved)?)
    }

    fn keep_profile(&self, profile: &Profile) -> Result<()> {
        self.vault.set(&self.profile_name(), &serde_json::to_string(profile)?)
    }

    pub fn is_connected(&self) -> bool {
        self.vault.has(&self.profile_name())
    }

    fn connect(&self) -> Result<()> {
        self.cancel_connect();
        let cancel = Arc::new(AtomicBool::new(false));
        *self.connecting.lock() = Some(cancel.clone());
        oauth::sign_in(self.login, &self.vault, &self.client, &cancel)?;
        *self.token.lock() = None;
        let profile = if self.login == Login::Twitch { twitch::profile(self) } else { youtube::profile(self) };
        match profile {
            Ok(profile) => self.keep_profile(&profile),
            Err(e) => {
                self.disconnect()?;
                Err(e)
            }
        }
    }

    fn cancel_connect(&self) {
        if let Some(cancel) = self.connecting.lock().take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn disconnect(&self) -> Result<()> {
        *self.token.lock() = None;
        self.vault.remove(self.login.vault_name())?;
        self.vault.remove(&self.profile_name())
    }

    fn token(&self) -> Result<String> {
        // twitch takes every refresh token only once, so nobody else may renew at the same time
        let mut token = self.token.lock();
        if let Some(token) = token.as_ref().filter(|t| t.is_fresh()) {
            return Ok(token.value.clone());
        }
        Ok(token.insert(oauth::renew(self.login, &self.vault, &self.client)?).value.clone())
    }

    pub fn call(&self, method: Method, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<Value> {
        let mut retried = false;
        loop {
            let token = self.token()?;
            let mut request = self.client.request(method.clone(), format!("{}/{path}", self.address)).query(query).bearer_auth(&token);
            if self.login == Login::Twitch {
                request = request.header("Client-Id", self.login.client_id().unwrap_or_default());
            }
            request = match body {
                Some(body) => request.json(body),
                // google wants the length of a post even when there is nothing in it
                None if method == Method::POST => request.body(""),
                None => request,
            };
            let response = request.send()?;
            let status = response.status();
            let text = response.text()?;
            if status.is_success() {
                return Ok(if text.is_empty() { Value::Null } else { serde_json::from_str(&text)? });
            }
            if status == StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                self.token.lock().take_if(|t| t.value == token);
                continue;
            }
            log::warn!("{} refused {path} with {status}: {}", self.login.label(), text.chars().take(400).collect::<String>());
            return Err(Refused::read(status, &text).into());
        }
    }
}

pub struct Platforms {
    pub client: Client,
    pub twitch: Account,
    pub youtube: Account,
}

/// A channel that has everything it needs to go live.
pub struct Ready {
    pub destination: Arc<Destination>,
    pub picture: Picture,
    pub broadcast: Option<youtube::Broadcast>,
}

impl Platforms {
    pub fn new(vault: &Arc<Vault>) -> Self {
        let client = transfer::client();
        Self {
            twitch: Account::new(Login::Twitch, "https://api.twitch.tv/helix", vault.clone(), client.clone()),
            youtube: Account::new(Login::Youtube, "https://www.googleapis.com/youtube/v3", vault.clone(), client.clone()),
            client,
        }
    }

    pub fn account(&self, platform: Platform) -> Result<&Account> {
        match platform {
            Platform::Twitch => Ok(&self.twitch),
            Platform::Youtube => Ok(&self.youtube),
            _ => bail!("this platform has no sign in for apps like sawthat"),
        }
    }

    pub fn states(&self) -> Vec<State> {
        [(Platform::Twitch, &self.twitch), (Platform::Youtube, &self.youtube)]
            .into_iter()
            .map(|(platform, account)| State { platform, available: account.login.client_id().is_ok(), name: account.profile().ok().map(|p| p.name) })
            .collect()
    }

    pub fn connect(&self, platform: Platform) -> Result<()> {
        self.account(platform)?.connect()
    }

    pub fn cancel_connect(&self) {
        self.twitch.cancel_connect();
        self.youtube.cancel_connect();
    }

    pub fn disconnect(&self, platform: Platform) -> Result<()> {
        let account = self.account(platform)?;
        if platform != Platform::Youtube {
            return account.disconnect();
        }
        let revoked = oauth::revoke(oauth::GOOGLE_REVOKE, Login::Youtube, &account.vault, &self.client);
        account.disconnect()?;
        revoked.map_err(|e| {
            log::warn!("google did not remove the access: {e:#}");
            anyhow!("signed out here, but google could not be reached. remove sawthat in your google account as well")
        })?;
        let drive = Login::Drive.vault_name();
        if account.vault.has(drive) && oauth::renew(Login::Drive, &account.vault, &self.client).is_err_and(|e| e.is::<SignedOut>()) {
            account.vault.remove(drive)?;
        }
        Ok(())
    }

    /// Youtube allows keeping a channel name for 30 days before it has to be asked for again.
    pub fn refresh_profile(&self) {
        let account = &self.youtube;
        let Ok(known) = account.profile() else { return };
        if chrono::Utc::now().timestamp() - known.checked < 25 * 24 * 3600 {
            return;
        }
        let refreshed = match youtube::profile(account) {
            Ok(profile) => account.keep_profile(&profile),
            Err(e) if e.is::<SignedOut>() => account.disconnect(),
            Err(e) => Err(e),
        };
        if let Err(e) = refreshed {
            log::warn!("the youtube channel could not be checked: {e:#}");
        }
    }

    fn category(&self, info: &Info, game: Option<&str>) -> Result<Option<Category>> {
        match game {
            Some(game) if info.follow_game => Ok(twitch::categories(&self.twitch, game)?.into_iter().find(|c| c.name.eq_ignore_ascii_case(game))),
            _ if info.follow_game => Ok(None),
            _ => Ok(info.category.clone()),
        }
    }

    fn set_twitch_info(&self, info: &Info, game: Option<&str>) -> Result<()> {
        twitch::set_info(&self.twitch, info, self.category(info, game)?.as_ref())
    }

    fn prepare(&self, vault: &Vault, streaming: &Streaming, channel: &Channel, game: Option<&str>) -> Result<Ready> {
        let picture = streaming.picture(channel);
        let info = streaming.info(channel);
        let ready = |server: &str, key: &str, broadcast| Ok(Ready { destination: Arc::new(Destination::new(&channel.id, &channel.name, server, key)?), picture: picture.clone(), broadcast });
        if !channel.login {
            let key = vault.get(&vault::stream_key(&channel.id)).ok_or_else(|| anyhow!("it has no stream key"))?;
            return ready(&channel.server, &key, None);
        }
        if channel.platform == Platform::Youtube {
            let (entrance, mut broadcast) = youtube::prepare(&self.youtube, info, game)?;
            broadcast.channel = channel.id.clone();
            return ready(&entrance.server, &entrance.key, Some(broadcast));
        }
        let key = twitch::stream_key(&self.twitch)?;
        if let Err(e) = self.set_twitch_info(info, game) {
            log::warn!("the title was not set on twitch: {e:#}");
        }
        ready(&channel.server, &key, None)
    }

    pub fn prepare_all(&self, vault: &Vault, streaming: &Streaming, game: Option<&str>) -> (Vec<Ready>, Vec<String>) {
        let results: Vec<_> = thread::scope(|scope| {
            let asked: Vec<_> = streaming.channels.iter().filter(|c| c.enabled).map(|c| (c, scope.spawn(|| self.prepare(vault, streaming, c, game)))).collect();
            asked.into_iter().map(|(c, work)| (c, work.join().unwrap_or_else(|_| Err(anyhow!("it crashed"))))).collect()
        });
        let (mut ready, mut failed) = (Vec::new(), Vec::new());
        for (channel, result) in results {
            match result {
                Ok(channel) => ready.push(channel),
                Err(e) => {
                    log::error!("{} could not go live: {e:#}", channel.name);
                    failed.push(format!("{}: {e}", channel.name));
                }
            }
        }
        (ready, failed)
    }
}

/// Brings the titles and the game of a running stream up to date.
pub fn update_info(shared: &Arc<Shared>, game: Option<String>, broadcasts: Vec<youtube::Broadcast>) {
    let shared = shared.clone();
    thread::spawn(move || {
        let streaming = shared.settings.lock().streaming.clone();
        for channel in streaming.channels.iter().filter(|c| c.enabled && c.login) {
            let info = streaming.info(channel);
            let updated = match channel.platform {
                Platform::Twitch => shared.platforms.set_twitch_info(info, game.as_deref()),
                _ => broadcasts.iter().filter(|b| b.channel == channel.id).try_for_each(|b| youtube::update(&shared.platforms.youtube, b, info)),
            };
            if let Err(e) = updated {
                log::warn!("the title was not changed on {}: {e:#}", channel.name);
                shared.notify(&format!("title not changed on {}", channel.name), &e.to_string(), None);
            }
        }
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::uploads::tests::script;
    use crossbeam_channel::Receiver;

    pub fn signed_in(login: Login, answers: Vec<(u16, &'static str, &'static str)>) -> (Account, Receiver<(String, Vec<u8>)>) {
        let (address, asked) = script(answers);
        let file = std::env::temp_dir().join(format!("sawthat-account-{}-{}.dat", std::process::id(), address.rsplit(':').next().unwrap()));
        let vault = Arc::new(Vault::open(file.clone()));
        let account = Account::new(login, &address, vault.clone(), transfer::client());
        vault.set(&account.profile_name(), r#"{"id":"42","name":"noah"}"#).unwrap();
        let _ = std::fs::remove_file(file);
        *account.token.lock() = Some(Token::lasting());
        (account, asked)
    }

    #[test]
    fn refusals_are_readable() {
        let google = Refused::read(StatusCode::FORBIDDEN, r#"{"error":{"code":403,"message":"The user is not enabled for live streaming.","errors":[{"reason":"liveStreamingNotEnabled"}]}}"#);
        assert!(google.to_string().starts_with("live streaming is not turned on"));
        assert_eq!(Refused::read(StatusCode::BAD_REQUEST, r#"{"error":"Bad Request","status":400,"message":"Tag is too long"}"#).to_string(), "tag is too long");
        assert_eq!(Refused::read(StatusCode::BAD_GATEWAY, "<html>").to_string(), "the request was refused");
    }
}
