use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use reqwest::blocking::{Client, RequestBuilder};
use reqwest::header::CONTENT_LENGTH;
use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};

use super::transfer::{check, encode, Upload, Uploaded};

#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub url: String,
    pub user: String,
    pub password: String,
}

impl Account {
    fn request(&self, client: &Client, method: &str, url: &str) -> Result<RequestBuilder> {
        Ok(client.request(Method::from_bytes(method.as_bytes())?, url).basic_auth(&self.user, Some(&self.password)))
    }

    fn base(&self) -> &str {
        self.url.trim().trim_end_matches('/')
    }

    pub fn label(&self) -> String {
        Url::parse(&self.url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default()
    }

    pub fn test(&self, client: &Client) -> Result<()> {
        if !Url::parse(self.base()).is_ok_and(|u| matches!(u.scheme(), "https" | "http")) {
            bail!("the address has to start with https://");
        }
        let response = self.request(client, "PROPFIND", &format!("{}/", self.base()))?.header("Depth", "0").send().map_err(|_| anyhow!("the server did not answer"))?;
        match response.status() {
            StatusCode::MULTI_STATUS => Ok(()),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => bail!("the user name or password is wrong"),
            status => bail!("this address is not a webdav folder ({})", status.as_u16()),
        }
    }

    fn size_of(&self, client: &Client, url: &str) -> Result<Option<Option<u64>>> {
        let response = self.request(client, "HEAD", url)?.send()?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = check(response)?;
        Ok(Some(response.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse().ok())))
    }
}

pub fn upload(account: &Account, client: &Client, file: &Upload) -> Result<Uploaded> {
    let mut folder = account.base().to_string();
    for name in ["sawthat"].into_iter().chain(file.folders.iter().map(String::as_str)) {
        folder = format!("{folder}/{}", encode(name));
        let made = account.request(client, "MKCOL", &format!("{folder}/"))?.send()?;
        if made.status() != StatusCode::METHOD_NOT_ALLOWED {
            check(made)?;
        }
    }
    let url = super::free_name(&file.name, |name| {
        let url = format!("{folder}/{}", encode(name));
        Ok(account.size_of(client, &url)?.is_none().then_some(url))
    })?;
    let sent = account.request(client, "PUT", &url)?.header("Content-Type", "video/mp4").timeout(Duration::from_secs(24 * 3600)).body(file.whole()?).send().map_err(Into::into).and_then(check);
    if let Err(e) = sent {
        let _ = account.request(client, "DELETE", &url)?.send();
        return Err(e);
    }
    let size = account.size_of(client, &url)?.ok_or_else(|| anyhow!("the server did not keep the file"))?;
    Ok(Uploaded { size, url: String::new() })
}
