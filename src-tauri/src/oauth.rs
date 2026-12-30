use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use reqwest::blocking::Client;
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::uploads::transfer::{check, refused};
use crate::vault::Vault;

const PORT: u16 = 47813;
const PATIENCE: Duration = Duration::from_secs(300);
const DONE: &str = "<!doctype html><meta charset=utf-8><title>sawthat</title><style>body{display:grid;place-items:center;height:100vh;margin:0;background:#151515;color:#ededed;font:15px system-ui}</style><p>";
const DEVICE: &str = "https://id.twitch.tv/oauth2/device";
pub const GOOGLE_REVOKE: &str = "https://oauth2.googleapis.com/revoke";

/// The service does not know the sign in anymore, so trying again is no use.
#[derive(Debug)]
pub struct SignedOut;

impl fmt::Display for SignedOut {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("the account has to be connected again")
    }
}

impl std::error::Error for SignedOut {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Login {
    Drive,
    Dropbox,
    Twitch,
    Youtube,
}

struct Provider {
    id: Option<&'static str>,
    secret: Option<&'static str>,
    authorize: &'static str,
    token: &'static str,
    redirect_host: &'static str,
    extra: &'static [(&'static str, &'static str)],
}

const fn google(scope: &'static [(&'static str, &'static str)]) -> Provider {
    Provider {
        id: option_env!("SAWTHAT_GOOGLE_ID"),
        secret: option_env!("SAWTHAT_GOOGLE_SECRET"),
        authorize: "https://accounts.google.com/o/oauth2/v2/auth",
        token: "https://oauth2.googleapis.com/token",
        redirect_host: "127.0.0.1",
        extra: scope,
    }
}

impl Login {
    pub fn label(self) -> &'static str {
        match self {
            Login::Drive => "google drive",
            Login::Dropbox => "dropbox",
            Login::Twitch => "twitch",
            Login::Youtube => "youtube",
        }
    }

    pub fn vault_name(self) -> &'static str {
        match self {
            Login::Drive => "google",
            Login::Dropbox => "dropbox",
            Login::Twitch => "twitch",
            Login::Youtube => "youtube",
        }
    }

    pub fn client_id(self) -> Result<&'static str> {
        self.provider().id.ok_or_else(|| anyhow!("this build of sawthat has no {} app id", self.label()))
    }

    fn provider(self) -> Provider {
        match self {
            Login::Drive => google(&[("scope", "https://www.googleapis.com/auth/drive.file"), ("access_type", "offline"), ("prompt", "consent")]),
            Login::Youtube => google(&[("scope", "https://www.googleapis.com/auth/youtube"), ("access_type", "offline"), ("prompt", "consent")]),
            Login::Dropbox => Provider {
                id: option_env!("SAWTHAT_DROPBOX_ID"),
                secret: None,
                authorize: "https://www.dropbox.com/oauth2/authorize",
                token: "https://api.dropboxapi.com/oauth2/token",
                redirect_host: "localhost",
                extra: &[("token_access_type", "offline")],
            },
            Login::Twitch => Provider {
                id: option_env!("SAWTHAT_TWITCH_ID"),
                secret: None,
                authorize: DEVICE,
                token: "https://id.twitch.tv/oauth2/token",
                redirect_host: "localhost",
                extra: &[("scopes", "channel:read:stream_key channel:manage:broadcast user:read:chat user:write:chat")],
            },
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Account {
    refresh: String,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Clone)]
pub struct Token {
    pub value: String,
    until: Instant,
}

impl Token {
    pub fn is_fresh(&self) -> bool {
        Instant::now() < self.until
    }

    #[cfg(test)]
    pub fn lasting() -> Self {
        Self { value: "token".into(), until: Instant::now() + PATIENCE }
    }
}

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

pub fn sign_in(login: Login, vault: &Vault, client: &Client, cancel: &AtomicBool) -> Result<()> {
    let provider = login.provider();
    let id = login.client_id()?;
    if login == Login::Twitch {
        return sign_in_with_code(login, &provider, id, vault, client, cancel);
    }
    let listener = TcpListener::bind(("127.0.0.1", PORT)).map_err(|e| anyhow!("the browser could not report back: {e}"))?;
    listener.set_nonblocking(true)?;

    let (verifier, state) = (random()?, random()?);
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let redirect = format!("http://{}:{PORT}", provider.redirect_host);
    let mut url = Url::parse(provider.authorize)?;
    url.query_pairs_mut()
        .extend_pairs([("client_id", id), ("redirect_uri", &redirect), ("response_type", "code"), ("state", &state), ("code_challenge", &challenge), ("code_challenge_method", "S256")])
        .extend_pairs(provider.extra);
    crate::commands::open_url(url.as_str())?;

    let (code, browser) = wait_for_code(&listener, &state, cancel)?;
    let form = vec![("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &redirect), ("code_verifier", &verifier), ("client_id", id)];
    let saved = save_account(login, &provider, form, vault, client);
    reply(browser, if saved.is_ok() { "sawthat is connected, you can close this page." } else { "sawthat could not finish connecting, go back to it to see why." });
    saved
}

/// Twitch gives apps without a secret no redirect back to them, only a code that is confirmed in the browser.
fn sign_in_with_code(login: Login, provider: &Provider, id: &str, vault: &Vault, client: &Client, cancel: &AtomicBool) -> Result<()> {
    let scopes = provider.extra[0];
    let code: DeviceCode = check(client.post(provider.authorize).form(&[("client_id", id), scopes]).send()?)?.json()?;
    crate::commands::open_url(&code.verification_uri)?;
    let form = [("client_id", id), scopes, ("device_code", &code.device_code), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")];
    let until = Instant::now() + Duration::from_secs(code.expires_in).min(PATIENCE);
    let mut ask_at = Instant::now();
    while Instant::now() < until {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        if Instant::now() < ask_at {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        ask_at = Instant::now() + Duration::from_secs(code.interval.max(1));
        let response = client.post(provider.token).form(&form).send()?;
        let status = response.status();
        if status.is_success() {
            return keep_account(login, response.json()?, vault);
        }
        let body = response.text().unwrap_or_default();
        if status != StatusCode::BAD_REQUEST || !body.contains("authorization_pending") {
            return Err(refused(status, &body));
        }
    }
    bail!("nobody signed in, try again")
}

fn save_account(login: Login, provider: &Provider, mut form: Vec<(&str, &str)>, vault: &Vault, client: &Client) -> Result<()> {
    form.extend(provider.secret.map(|secret| ("client_secret", secret)));
    keep_account(login, check(client.post(provider.token).form(&form).send()?)?.json()?, vault)
}

fn keep_account(login: Login, tokens: Tokens, vault: &Vault) -> Result<()> {
    let refresh = tokens.refresh_token.ok_or_else(|| anyhow!("{} did not allow staying signed in", login.label()))?;
    vault.set(login.vault_name(), &serde_json::to_string(&Account { refresh })?)
}

pub fn renew(login: Login, vault: &Vault, client: &Client) -> Result<Token> {
    let saved = vault.get(login.vault_name()).ok_or_else(|| anyhow!("{} is not connected", login.label()))?;
    let account: Account = serde_json::from_str(&saved)?;
    let provider = login.provider();
    let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", account.refresh.as_str()), ("client_id", login.client_id()?)];
    form.extend(provider.secret.map(|secret| ("client_secret", secret)));
    let response = client.post(provider.token).form(&form).send()?;
    if response.status() == StatusCode::BAD_REQUEST {
        log::warn!("{} did not renew the sign in: {}", login.label(), response.text().unwrap_or_default());
        return Err(SignedOut.into());
    }
    let tokens: Tokens = check(response)?.json()?;
    if let Some(refresh) = tokens.refresh_token.filter(|next| *next != account.refresh) {
        vault.set(login.vault_name(), &serde_json::to_string(&Account { refresh })?)?;
    }
    Ok(Token { value: tokens.access_token, until: Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(300)) })
}

/// Google takes back everything the account allowed sawthat at once, so this ends drive and youtube together.
pub fn revoke(address: &str, login: Login, vault: &Vault, client: &Client) -> Result<()> {
    let Some(saved) = vault.get(login.vault_name()) else { return Ok(()) };
    let account: Account = serde_json::from_str(&saved)?;
    let response = client.post(address).form(&[("token", &account.refresh)]).send()?;
    let status = response.status();
    let body = response.text().unwrap_or_default();
    if status.is_success() || body.contains("invalid_token") {
        return Ok(());
    }
    Err(refused(status, &body))
}

fn wait_for_code(listener: &TcpListener, state: &str, cancel: &AtomicBool) -> Result<(String, TcpStream)> {
    let asked = Instant::now();
    while asked.elapsed() < PATIENCE {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(code) = read_answer(stream, state) {
                    return code;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.into()),
        }
    }
    bail!("nobody signed in, try again")
}

fn read_answer(mut stream: TcpStream, state: &str) -> Option<Result<(String, TcpStream)>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut request = Vec::new();
    let mut part = [0; 2048];
    while !request.windows(2).any(|w| w == b"\r\n") && request.len() < 16384 {
        match stream.read(&mut part) {
            Ok(read) if read > 0 => request.extend(&part[..read]),
            _ => break,
        }
    }
    match parse_answer(&String::from_utf8_lossy(&request), state) {
        Some(Ok(code)) => Some(Ok((code, stream))),
        Some(Err(e)) => {
            reply(stream, "sawthat was not connected, you can close this page.");
            Some(Err(e))
        }
        None => {
            reply(stream, "nothing to see here.");
            None
        }
    }
}

fn reply(mut stream: TcpStream, text: &str) {
    let page = format!("{DONE}{text}</p>");
    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
}

fn parse_answer(request: &str, state: &str) -> Option<Result<String>> {
    let path = request.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse("http://localhost").ok()?.join(path).ok()?;
    let find = |name: &str| url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned());
    if find("state")? != state {
        return None;
    }
    match find("code") {
        Some(code) => Some(Ok(code)),
        None => Some(Err(anyhow!("the sign in was not allowed"))),
    }
}

pub struct Session<'a> {
    login: Login,
    vault: &'a Vault,
    pub client: &'a Client,
    token: Option<Token>,
}

impl<'a> Session<'a> {
    pub fn new(login: Login, vault: &'a Vault, client: &'a Client) -> Self {
        Self { login, vault, client, token: None }
    }

    #[cfg(test)]
    pub fn signed_in(vault: &'a Vault, client: &'a Client) -> Self {
        Self { login: Login::Drive, vault, client, token: Some(Token::lasting()) }
    }

    pub fn token(&mut self) -> Result<String> {
        if let Some(token) = self.token.as_ref().filter(|t| t.is_fresh()) {
            return Ok(token.value.clone());
        }
        Ok(self.token.insert(renew(self.login, self.vault, self.client)?).value.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_answers_to_our_own_question_count() {
        assert_eq!(parse_answer("GET /?state=abc&code=4%2F0x HTTP/1.1\r\n", "abc").unwrap().unwrap(), "4/0x");
        assert!(parse_answer("GET /?state=abc&error=access_denied HTTP/1.1\r\n", "abc").unwrap().is_err());
        assert!(parse_answer("GET /?state=other&code=x HTTP/1.1\r\n", "abc").is_none());
        assert!(parse_answer("GET /favicon.ico HTTP/1.1\r\n", "abc").is_none());
    }

    #[test]
    fn access_that_is_already_gone_counts_as_removed() {
        let (address, asked) = crate::uploads::tests::script(vec![(200, "", ""), (400, "", r#"{"error":"invalid_token"}"#), (503, "", "")]);
        let file = std::env::temp_dir().join(format!("sawthat-revoke-{}.dat", std::process::id()));
        let vault = Vault::open(file.clone());
        let client = crate::uploads::transfer::client();
        let revoke = || revoke(&address, Login::Youtube, &vault, &client);
        assert!(revoke().is_ok());
        assert!(asked.try_recv().is_err());

        vault.set("youtube", r#"{"refresh":"1//abc"}"#).unwrap();
        assert!(revoke().is_ok());
        assert_eq!(asked.recv().unwrap().1, b"token=1%2F%2Fabc");
        assert!(revoke().is_ok());
        assert!(revoke().is_err());
        std::fs::remove_file(file).unwrap();
    }
}
