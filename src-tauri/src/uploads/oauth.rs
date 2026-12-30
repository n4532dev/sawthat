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

use super::transfer::{check, refused};
use super::Service;
use crate::vault::Vault;

const PORT: u16 = 47813;
const PATIENCE: Duration = Duration::from_secs(300);
const DONE: &str = "<!doctype html><meta charset=utf-8><title>sawthat</title><style>body{display:grid;place-items:center;height:100vh;margin:0;background:#151515;color:#ededed;font:15px system-ui}</style><p>";

struct Provider {
    id: Option<&'static str>,
    secret: Option<&'static str>,
    authorize: &'static str,
    token: &'static str,
    redirect_host: &'static str,
    extra: &'static [(&'static str, &'static str)],
}

fn provider(service: Service) -> Result<Provider> {
    Ok(match service {
        Service::Google => Provider {
            id: option_env!("SAWTHAT_GOOGLE_ID"),
            secret: option_env!("SAWTHAT_GOOGLE_SECRET"),
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            token: "https://oauth2.googleapis.com/token",
            redirect_host: "127.0.0.1",
            extra: &[("scope", "https://www.googleapis.com/auth/drive.file"), ("access_type", "offline"), ("prompt", "consent")],
        },
        Service::Dropbox => Provider {
            id: option_env!("SAWTHAT_DROPBOX_ID"),
            secret: None,
            authorize: "https://www.dropbox.com/oauth2/authorize",
            token: "https://api.dropboxapi.com/oauth2/token",
            redirect_host: "localhost",
            extra: &[("token_access_type", "offline")],
        },
        Service::Webdav | Service::S3 => bail!("this service does not use a browser sign in"),
    })
}

pub fn is_available(service: Service) -> bool {
    provider(service).is_ok_and(|p| p.id.is_some())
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

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

pub fn sign_in(service: Service, vault: &Vault, client: &Client, cancel: &AtomicBool) -> Result<()> {
    let provider = provider(service)?;
    let id = provider.id.ok_or_else(|| anyhow!("this build of sawthat has no {} app id", service.label()))?;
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
    let saved = save_account(service, &provider, form, vault, client);
    reply(browser, if saved.is_ok() { "sawthat is connected, you can close this page." } else { "sawthat could not finish connecting, go back to it to see why." });
    saved
}

fn save_account(service: Service, provider: &Provider, mut form: Vec<(&str, &str)>, vault: &Vault, client: &Client) -> Result<()> {
    form.extend(provider.secret.map(|secret| ("client_secret", secret)));
    let tokens: Tokens = check(client.post(provider.token).form(&form).send()?)?.json()?;
    let refresh = tokens.refresh_token.ok_or_else(|| anyhow!("{} did not allow staying signed in", service.label()))?;
    vault.set(service.vault_name(), &serde_json::to_string(&Account { refresh })?)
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
    service: Service,
    vault: &'a Vault,
    pub client: &'a Client,
    token: Option<(String, Instant)>,
}

impl<'a> Session<'a> {
    pub fn new(service: Service, vault: &'a Vault, client: &'a Client) -> Self {
        Self { service, vault, client, token: None }
    }

    #[cfg(test)]
    pub fn signed_in(vault: &'a Vault, client: &'a Client) -> Self {
        Self { service: Service::Google, vault, client, token: Some(("token".into(), Instant::now() + PATIENCE)) }
    }

    pub fn token(&mut self) -> Result<String> {
        if let Some((token, until)) = &self.token {
            if Instant::now() < *until {
                return Ok(token.clone());
            }
        }
        let saved = self.vault.get(self.service.vault_name()).ok_or_else(|| anyhow!("{} is not connected", self.service.label()))?;
        let account: Account = serde_json::from_str(&saved)?;
        let provider = provider(self.service)?;
        let id = provider.id.ok_or_else(|| anyhow!("this build of sawthat has no {} app id", self.service.label()))?;
        let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", account.refresh.as_str()), ("client_id", id)];
        form.extend(provider.secret.map(|secret| ("client_secret", secret)));
        let response = self.client.post(provider.token).form(&form).send()?;
        if response.status() == StatusCode::BAD_REQUEST {
            log::warn!("{} did not renew the sign in: {}", self.service.label(), response.text().unwrap_or_default());
            return Err(refused(StatusCode::UNAUTHORIZED, ""));
        }
        let tokens: Tokens = check(response)?.json()?;
        if let Some(refresh) = tokens.refresh_token.filter(|next| *next != account.refresh) {
            self.vault.set(self.service.vault_name(), &serde_json::to_string(&Account { refresh })?)?;
        }
        let until = Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(300));
        self.token = Some((tokens.access_token.clone(), until));
        Ok(tokens.access_token)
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
}
