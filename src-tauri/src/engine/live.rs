use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use crossbeam_channel::{bounded, unbounded, Receiver, RecvTimeoutError, Sender};
use parking_lot::Mutex;
use serde::Serialize;

use super::av::{Muxer, Packet};
use super::sink::{Layout, Msg};

const QUEUE: usize = 1000;
const LONGEST_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Connecting,
    Live,
    Retrying,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub phase: Phase,
    pub error: Option<String>,
    pub kbps: u32,
    pub dropped: u64,
}

struct Progress {
    health: Health,
    counted_from: Instant,
    bytes: usize,
}

pub struct Destination {
    pub id: String,
    pub name: String,
    server: String,
    app: String,
    key: String,
    progress: Mutex<Progress>,
}

impl Destination {
    pub fn new(id: &str, name: &str, server: &str, key: &str) -> Result<Self> {
        let server = server.trim();
        let address = server.strip_prefix("rtmps://").or_else(|| server.strip_prefix("rtmp://")).ok_or_else(|| anyhow!("the server of {name} has to start with rtmp:// or rtmps://"))?;
        let (host, app) = address.split_once('/').unwrap_or((address, ""));
        let app = app.trim_matches('/');
        if host.is_empty() || app.is_empty() {
            bail!("the server address of {name} is not complete");
        }
        let health = Health { phase: Phase::Connecting, error: None, kbps: 0, dropped: 0 };
        Ok(Self {
            id: id.into(),
            name: name.into(),
            server: server.into(),
            app: app.into(),
            key: key.trim().trim_start_matches('/').into(),
            progress: Mutex::new(Progress { health, counted_from: Instant::now(), bytes: 0 }),
        })
    }

    pub fn health(&self) -> Health {
        self.progress.lock().health.clone()
    }

    fn enter(&self, phase: Phase, error: Option<String>) {
        let mut progress = self.progress.lock();
        progress.health.phase = phase;
        progress.health.error = error;
        progress.health.kbps = 0;
        progress.counted_from = Instant::now();
        progress.bytes = 0;
    }

    fn sent(&self, bytes: usize) {
        let mut progress = self.progress.lock();
        progress.bytes += bytes;
        let passed = progress.counted_from.elapsed().as_secs_f64();
        if passed > 2.0 {
            progress.health.kbps = (progress.bytes as f64 * 8.0 / 1000.0 / passed) as u32;
            progress.counted_from = Instant::now();
            progress.bytes = 0;
        }
    }
}

struct Part {
    stream: usize,
    packet: Packet,
}

struct Outlet {
    destination: Arc<Destination>,
    parts: Sender<Arc<Part>>,
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
    skipping: bool,
}

impl Outlet {
    fn open(destination: Arc<Destination>, layout: Arc<Layout>) -> Result<Self> {
        let (parts, incoming) = bounded(QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (destination, stop) = (destination.clone(), stop.clone());
            thread::Builder::new().name("live".into()).spawn(move || keep_connected(&destination, &layout, incoming, stop))?
        };
        Ok(Self { destination, parts, stop, worker, skipping: false })
    }

    fn push(&mut self, part: &Arc<Part>) {
        if self.skipping {
            self.skipping = !(part.stream == 0 && part.packet.is_key() && self.parts.len() < QUEUE / 2);
        }
        if !self.skipping && self.parts.try_send(part.clone()).is_ok() {
            return;
        }
        self.skipping = true;
        let mut progress = self.destination.progress.lock();
        if part.stream == 0 && progress.health.phase == Phase::Live {
            progress.health.dropped += 1;
        }
    }

    fn close(self) {
        drop(self.parts);
        if self.destination.health().phase != Phase::Live {
            self.stop.store(true, Ordering::Relaxed);
        }
        let asked = Instant::now();
        while !self.worker.is_finished() && asked.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(20));
        }
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.worker.join();
    }
}

pub fn spawn(layout: Layout, destinations: Vec<Arc<Destination>>) -> Result<(Sender<Msg>, JoinHandle<()>)> {
    let layout = Arc::new(layout);
    let mut outlets = destinations.into_iter().map(|d| Outlet::open(d, layout.clone())).collect::<Result<Vec<_>>>()?;
    let (tx, rx) = unbounded();
    let worker = thread::Builder::new().name("live splitter".into()).spawn(move || {
        for msg in rx {
            if let Msg::Packet { stream, packet, .. } = msg {
                let part = Arc::new(Part { stream, packet });
                outlets.iter_mut().for_each(|outlet| outlet.push(&part));
            }
        }
        let closing: Vec<_> = outlets.into_iter().map(|outlet| thread::spawn(move || outlet.close())).collect();
        for outlet in closing {
            let _ = outlet.join();
        }
    })?;
    Ok((tx, worker))
}

fn keep_connected(destination: &Destination, layout: &Layout, parts: Receiver<Arc<Part>>, stop: Arc<AtomicBool>) {
    let mut wait = Duration::from_secs(1);
    loop {
        let connected = Instant::now();
        let Err(e) = send(destination, layout, &parts, &stop) else { return };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        log::warn!("the stream to {} stopped: {e:#}", destination.name);
        destination.enter(Phase::Retrying, Some(e.to_string()));
        if connected.elapsed() > Duration::from_secs(60) {
            wait = Duration::from_secs(1);
        }
        let retry_at = Instant::now() + wait;
        loop {
            match parts.recv_deadline(retry_at) {
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

fn send(destination: &Destination, layout: &Layout, parts: &Receiver<Arc<Part>>, stop: &Arc<AtomicBool>) -> Result<()> {
    let params: Vec<_> = [Some(&layout.video), layout.audio.as_ref()].into_iter().flatten().collect();
    let mut muxer = Muxer::live(&destination.server, &destination.app, &destination.key, &params, stop.clone())?;
    while parts.try_recv().is_ok() {}

    let mut origin = None;
    for part in parts {
        let (stream, packet) = (part.stream, &part.packet);
        if origin.is_none() && stream == 0 && packet.is_key() {
            origin = Some(packet.pts());
            log::info!("live on {}", destination.name);
            destination.enter(Phase::Live, None);
        }
        let Some(origin) = origin else { continue };
        let pts = packet.pts() - origin * layout.rate(stream) / layout.fps as i64;
        if pts < 0 {
            continue;
        }
        if !muxer.write(stream, packet.data(), pts, layout.duration(stream), packet.is_key()) {
            bail!("the connection was lost");
        }
        destination.sent(packet.data().len());
    }
    muxer.finish();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses_are_checked() {
        let server = |address| Destination::new("a", "twitch", address, " key ");
        let good = server(" rtmps://live-api-s.facebook.com:443/rtmp/ ").unwrap();
        assert_eq!((good.app.as_str(), good.key.as_str()), ("rtmp", "key"));
        assert_eq!(server("rtmp://localhost/live/room").unwrap().app, "live/room");
        assert!(server("https://twitch.tv/app").is_err());
        assert!(server("rtmp://localhost").is_err());
        assert!(server("rtmp:///live").is_err());
    }
}
