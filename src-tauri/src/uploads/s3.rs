use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use reqwest::blocking::{Body, Client, Response};
use reqwest::header::{CONTENT_LENGTH, ETAG};
use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::transfer::{check, encode, encode_path, Chunks, Step, Temporary, Upload, Uploaded, CHUNK, CHUNK_TIME};

const MOST_PARTS: u64 = 10_000;
const UNSIGNED: &str = "UNSIGNED-PAYLOAD";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub key_id: String,
    pub secret: String,
}

struct Transfer<'a> {
    file: &'a Upload,
    account: &'a Account,
    client: &'a Client,
    key: String,
    id: String,
    tags: Vec<String>,
}

impl Account {
    pub fn label(&self) -> String {
        self.bucket.clone()
    }

    pub fn test(&self, client: &Client) -> Result<()> {
        if self.bucket.trim().is_empty() || self.key_id.trim().is_empty() || self.secret.trim().is_empty() {
            bail!("fill in the bucket, the key id and the secret");
        }
        let response = self.request(client, Method::GET, "", &[("list-type", "2"), ("max-keys", "1")], None)?.map_err(|_| anyhow!("the server did not answer"))?;
        match response.status() {
            status if status.is_success() => Ok(()),
            StatusCode::NOT_FOUND => bail!("there is no bucket with that name"),
            StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => bail!("the key is wrong or cannot list this bucket"),
            StatusCode::MOVED_PERMANENTLY | StatusCode::BAD_REQUEST => bail!("the region or endpoint does not fit this bucket"),
            status => bail!("the server refused the key ({})", status.as_u16()),
        }
    }

    /// The outer result is about the request itself, the inner one about the network.
    fn request(&self, client: &Client, method: Method, key: &str, query: &[(&str, &str)], body: Option<Body>) -> Result<reqwest::Result<Response>> {
        let endpoint = Url::parse(self.endpoint.trim().trim_end_matches('/')).ok().filter(|u| matches!(u.scheme(), "https" | "http") && u.has_host());
        let endpoint = endpoint.ok_or_else(|| anyhow!("the endpoint has to start with https://"))?;
        let host = match endpoint.port() {
            Some(port) => format!("{}:{port}", endpoint.host_str().unwrap_or_default()),
            None => endpoint.host_str().unwrap_or_default().to_string(),
        };
        let path = format!("/{}/{}", encode(self.bucket.trim()), encode_path(key));
        let path = if key.is_empty() { path.trim_end_matches('/').to_string() } else { path };
        let mut query: Vec<_> = query.iter().map(|(name, value)| format!("{}={}", encode(name), encode(value))).collect();
        query.sort();
        let query = query.join("&");
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let region = Some(self.region.trim()).filter(|r| !r.is_empty()).unwrap_or("auto");
        let headers = [("host", host.as_str()), ("x-amz-content-sha256", UNSIGNED), ("x-amz-date", stamp.as_str())];
        let authorization = sign(self.key_id.trim(), self.secret.trim(), region, method.as_str(), &path, &query, &headers, &stamp);

        let url = Url::parse(&format!("{}://{host}{path}?{query}", endpoint.scheme()))?;
        let mut request = client.request(method, url).header("x-amz-content-sha256", UNSIGNED).header("x-amz-date", &stamp).header("Authorization", authorization);
        if let Some(body) = body {
            request = request.timeout(CHUNK_TIME).body(body);
        }
        Ok(request.send())
    }

    fn size_of(&self, client: &Client, key: &str) -> Result<Option<Option<u64>>> {
        let response = self.request(client, Method::HEAD, key, &[], None)??;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = check(response)?;
        Ok(Some(response.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse().ok())))
    }
}

fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new().chain_update(block.map(|b| b ^ 0x36)).chain_update(message).finalize();
    Sha256::new().chain_update(block.map(|b| b ^ 0x5c)).chain_update(inner).finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[allow(clippy::too_many_arguments)]
fn sign(key_id: &str, secret: &str, region: &str, method: &str, path: &str, query: &str, headers: &[(&str, &str)], stamp: &str) -> String {
    let names = headers.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(";");
    let listed: String = headers.iter().map(|(name, value)| format!("{name}:{value}\n")).collect();
    let payload = headers.iter().find(|(name, _)| *name == "x-amz-content-sha256").map_or(UNSIGNED, |(_, value)| value);
    let canonical = format!("{method}\n{path}\n{query}\n{listed}\n{names}\n{payload}");
    let day = &stamp[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let message = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
    let key = [day, region, "s3", "aws4_request"].iter().fold(format!("AWS4{secret}").into_bytes(), |key, part| hmac(&key, part.as_bytes()).to_vec());
    format!("AWS4-HMAC-SHA256 Credential={key_id}/{scope},SignedHeaders={names},Signature={}", hex(&hmac(&key, message.as_bytes())))
}

pub fn upload(account: &Account, client: &Client, file: &Upload) -> Result<Uploaded> {
    if file.size > CHUNK * MOST_PARTS {
        bail!("the file is too big for this service");
    }
    let folder = ["sawthat"].into_iter().chain(file.folders.iter().map(String::as_str)).collect::<Vec<_>>().join("/");
    let key = super::free_name(&file.name, |name| {
        let key = format!("{folder}/{name}");
        Ok(account.size_of(client, &key)?.is_none().then_some(key))
    })?;
    let started = check(account.request(client, Method::POST, &key, &[("uploads", "")], None)??)?.text()?;
    let id = between(&started, "<UploadId>", "</UploadId>").ok_or_else(|| anyhow!("the server did not start the upload"))?.to_string();

    let mut transfer = Transfer { file, account, client, key: key.clone(), id: id.clone(), tags: Vec::new() };
    let result = file.send(&mut transfer);
    if result.is_err() {
        // unfinished parts stay on the bill until they are thrown away
        let _ = account.request(client, Method::DELETE, &key, &[("uploadId", &id)], None);
        return result;
    }
    let size = account.size_of(client, &key)?.ok_or_else(|| anyhow!("the server did not keep the file"))?;
    Ok(Uploaded { size, url: String::new() })
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &text[text.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

impl Transfer<'_> {
    fn finish(&self) -> Result<Step> {
        let parts: String = self.tags.iter().enumerate().map(|(i, tag)| format!("<Part><PartNumber>{}</PartNumber><ETag>{tag}</ETag></Part>", i + 1)).collect();
        let body = format!("<CompleteMultipartUpload>{parts}</CompleteMultipartUpload>");
        let answer = check(self.account.request(self.client, Method::POST, &self.key, &[("uploadId", &self.id)], Some(body.into()))??)?.text()?;
        // s3 can still fail after it has answered with 200
        if answer.contains("<Error>") {
            bail!(Temporary("the server could not put the file together".into()));
        }
        Ok(Step::Done(Uploaded { size: None, url: String::new() }))
    }
}

impl Chunks for Transfer<'_> {
    fn put(&mut self, offset: u64, chunk: &[u8]) -> Result<Step> {
        let index = (offset / CHUNK) as usize;
        let number = (index + 1).to_string();
        let query = [("partNumber", number.as_str()), ("uploadId", self.id.as_str())];
        let response = check(self.account.request(self.client, Method::PUT, &self.key, &query, Some(self.file.body(chunk)))??)?;
        let tag = response.headers().get(ETAG).and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow!("the server did not confirm the upload"))?;
        self.tags.truncate(index);
        self.tags.push(tag.replace('"', "&quot;"));
        let end = offset + chunk.len() as u64;
        if end == self.file.size { self.finish() } else { Ok(Step::Next(end)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_matches_the_example_from_amazon() {
        let empty = hex(&Sha256::digest(b""));
        let headers = [("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", empty.as_str()), ("x-amz-date", "20130524T000000Z")];
        let signed = sign("AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "us-east-1", "GET", "/test.txt", "", &headers, "20130524T000000Z");
        assert!(signed.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{signed}");
    }
}
