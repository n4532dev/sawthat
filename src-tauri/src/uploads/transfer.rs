use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use reqwest::blocking::{Body, Client, Response};
use reqwest::StatusCode;

/// Dropbox wants multiples of 4 mib and google multiples of 256 kib, this fits both.
pub const CHUNK: u64 = 20 << 20;
pub const CHUNK_TIME: Duration = Duration::from_secs(600);
const TRIES: u32 = 6;

#[derive(Debug)]
pub struct Temporary(pub String);

impl std::fmt::Display for Temporary {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Temporary {}

pub fn is_temporary(e: &anyhow::Error) -> bool {
    e.is::<Temporary>() || e.downcast_ref::<reqwest::Error>().is_some_and(|e| !e.is_builder() && !e.is_decode())
}

pub fn client() -> Client {
    // fails when the updater was first, which is fine. it uses ring as well, so nothing else has to be shipped
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    Client::builder()
        .user_agent("sawthat")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .tcp_keepalive(Duration::from_secs(30))
        .build()
        .expect("the http client could not start")
}

pub fn check(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(refused(status, &response.text().unwrap_or_default()))
}

pub fn refused(status: StatusCode, body: &str) -> anyhow::Error {
    log::warn!("upload request failed with {status}: {}", body.chars().take(400).collect::<String>());
    let limited = status == StatusCode::FORBIDDEN && body.to_lowercase().contains("ratelimitexceeded");
    if status.is_server_error() && status != StatusCode::INSUFFICIENT_STORAGE || limited || matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT) {
        return Temporary(format!("the server is busy ({})", status.as_u16())).into();
    }
    let full = ["storageQuotaExceeded", "insufficient_space"].iter().any(|reason| body.contains(reason));
    if full || status == StatusCode::INSUFFICIENT_STORAGE {
        return anyhow!("there is no space left in the account");
    }
    match status {
        StatusCode::UNAUTHORIZED => anyhow!("the account has to be connected again"),
        StatusCode::FORBIDDEN => anyhow!("the account does not allow this"),
        _ => anyhow!("the server refused the request ({})", status.as_u16()),
    }
}

#[derive(Default)]
pub struct Progress {
    pub sent: AtomicU64,
    pub stop: AtomicBool,
}

pub struct Upload {
    pub path: PathBuf,
    pub size: u64,
    pub folders: Vec<String>,
    pub name: String,
    pub progress: Arc<Progress>,
}

pub struct Uploaded {
    pub size: Option<u64>,
    pub url: String,
}

pub enum Step {
    Next(u64),
    Done(Uploaded),
}

pub trait Chunks {
    fn put(&mut self, offset: u64, chunk: &[u8]) -> Result<Step>;

    fn resume(&mut self, offset: u64) -> Result<Step> {
        Ok(Step::Next(offset))
    }
}

impl Upload {
    pub fn remote_path(&self) -> String {
        self.folders.iter().chain([&self.name]).map(String::as_str).collect::<Vec<_>>().join("/")
    }

    pub fn body(&self, chunk: &[u8]) -> Body {
        Body::sized(Counted { inner: io::Cursor::new(chunk.to_vec()), progress: self.progress.clone() }, chunk.len() as u64)
    }

    pub fn whole(&self) -> Result<Body> {
        self.progress.sent.store(0, Ordering::Relaxed);
        Ok(Body::sized(Counted { inner: File::open(&self.path)?, progress: self.progress.clone() }, self.size))
    }

    pub fn is_cancelled(&self) -> bool {
        self.progress.stop.load(Ordering::Relaxed)
    }

    fn wait(&self, time: Duration) {
        for _ in 0..time.as_millis() / 100 {
            if self.is_cancelled() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn send(&self, chunks: &mut dyn Chunks) -> Result<Uploaded> {
        let mut file = File::open(&self.path)?;
        let mut buffer = Vec::with_capacity(CHUNK.min(self.size) as usize);
        let mut offset = 0;
        let mut failures = 0;
        let mut lost = false;
        loop {
            if self.is_cancelled() {
                bail!("cancelled");
            }
            self.progress.sent.store(offset, Ordering::Relaxed);
            let result = if lost {
                chunks.resume(offset)
            } else {
                buffer.clear();
                file.seek(SeekFrom::Start(offset))?;
                (&file).take(CHUNK).read_to_end(&mut buffer)?;
                chunks.put(offset, &buffer)
            };
            let error = match result {
                Ok(Step::Done(uploaded)) => return Ok(uploaded),
                Ok(Step::Next(next)) if next > self.size => bail!("the server lost track of the upload"),
                Ok(Step::Next(next)) => {
                    let stuck = !lost && next <= offset;
                    if next > offset {
                        failures = 0;
                    }
                    lost = next == self.size;
                    offset = next;
                    if !stuck && !lost {
                        continue;
                    }
                    anyhow!(Temporary("the server did not confirm the upload".into()))
                }
                Err(e) => {
                    lost = true;
                    e
                }
            };
            if !is_temporary(&error) || failures == TRIES || self.is_cancelled() {
                return Err(error);
            }
            log::info!("upload interrupted, trying again: {error:#}");
            self.wait(Duration::from_secs(1 << failures));
            failures += 1;
        }
    }
}

struct Counted<R> {
    inner: R,
    progress: Arc<Progress>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.progress.stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let read = self.inner.read(out)?;
        self.progress.sent.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

pub fn encode(text: &str) -> String {
    text.bytes().fold(String::with_capacity(text.len()), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

pub fn encode_path(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}
