mod kick;
mod rumble;
mod socket;
mod twitch;
mod youtube;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::platforms::Platforms;
use crate::settings::{Channel, Platform};
use crate::vault::{self, Vault};

pub use kick::tidy_name;
pub use rumble::check_address;

const KEPT: usize = 200;
const LONGEST_WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Owner,
    Moderator,
    Vip,
    Subscriber,
    Verified,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Part {
    pub text: String,
    pub image: Option<String>,
}

impl Part {
    fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), image: None }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    pub id: String,
    pub platform: Platform,
    pub name: String,
    pub color: Option<String>,
    pub roles: Vec<Role>,
    pub parts: Vec<Part>,
    pub paid: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Origin {
    Twitch,
    Youtube(Option<String>),
    Kick(String),
    Rumble,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Connecting,
    Connected,
    Waiting,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    channel: String,
    platform: Platform,
    name: String,
    phase: Phase,
    note: String,
    writable: bool,
}

struct Reader {
    origin: Origin,
    source: Source,
    stop: Arc<AtomicBool>,
    youtube_chat: Option<String>,
}

/// One chat out of all platforms.
pub struct Chat {
    app: Option<AppHandle>,
    messages: Mutex<VecDeque<Arc<Message>>>,
    readers: Mutex<Vec<Reader>>,
    version: AtomicU64,
}

pub struct Feed {
    chat: Arc<Chat>,
    channel: String,
    stop: Arc<AtomicBool>,
}

impl Feed {
    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn connected(&self) {
        self.chat.enter(self, Phase::Connected, "");
    }

    fn add(&self, messages: Vec<Message>) {
        if !self.is_stopped() {
            self.chat.add(messages);
        }
    }

    fn remove(&self, gone: impl Fn(&Message) -> bool) {
        self.chat.remove(gone);
    }

    fn wait(&self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until && !self.is_stopped() {
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn origin(channel: &Channel, vault: &Vault, platforms: &Platforms, broadcast_chat: Option<&str>) -> Option<Origin> {
    match channel.platform {
        Platform::Twitch if channel.login && platforms.twitch.is_connected() => Some(Origin::Twitch),
        Platform::Youtube if channel.login && platforms.youtube.is_connected() => Some(Origin::Youtube(broadcast_chat.map(String::from))),
        Platform::Kick if !channel.chat_name.is_empty() => Some(Origin::Kick(channel.chat_name.clone())),
        Platform::Rumble if vault.has(&vault::chat_address(&channel.id)) => Some(Origin::Rumble),
        _ => None,
    }
}

impl Chat {
    pub fn new(app: Option<AppHandle>) -> Arc<Self> {
        Arc::new(Self { app, messages: Mutex::default(), readers: Mutex::default(), version: AtomicU64::new(0) })
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn latest(&self, count: usize) -> Vec<Arc<Message>> {
        let messages = self.messages.lock();
        messages.iter().skip(messages.len().saturating_sub(count)).cloned().collect()
    }

    pub fn sources(&self) -> Vec<Source> {
        self.readers.lock().iter().map(|r| r.source.clone()).collect()
    }

    fn emit(&self, event: &str, payload: impl Serialize + Clone) {
        if let Some(app) = &self.app {
            let _ = app.emit_to("chat", event, payload);
        }
    }

    pub fn add(&self, new: Vec<Message>) {
        let mut messages = self.messages.lock();
        let new: Vec<_> = new.into_iter().filter(|n| !messages.iter().any(|m| m.id == n.id && m.platform == n.platform)).map(Arc::new).collect();
        if new.is_empty() {
            return;
        }
        messages.extend(new.iter().cloned());
        let extra = messages.len().saturating_sub(KEPT);
        messages.drain(..extra);
        drop(messages);
        self.version.fetch_add(1, Ordering::Relaxed);
        self.emit("chat", new.iter().map(|m| Message::clone(m)).collect::<Vec<_>>());
    }

    fn remove(&self, gone: impl Fn(&Message) -> bool) {
        let mut ids = Vec::new();
        self.messages.lock().retain(|m| {
            let gone = gone(m);
            if gone {
                ids.push(m.id.clone());
            }
            !gone
        });
        if !ids.is_empty() {
            self.version.fetch_add(1, Ordering::Relaxed);
            self.emit("chat-removed", ids);
        }
    }

    fn enter(&self, feed: &Feed, phase: Phase, note: &str) {
        let mut readers = self.readers.lock();
        let Some(reader) = readers.iter_mut().find(|r| Arc::ptr_eq(&r.stop, &feed.stop)) else { return };
        if reader.source.phase == phase && reader.source.note == note {
            return;
        }
        reader.source.phase = phase;
        reader.source.note = note.into();
        drop(readers);
        self.emit("chat-sources", self.sources());
    }

    fn youtube_chat(&self, channel: &str) -> Option<String> {
        self.readers.lock().iter().find(|r| r.source.channel == channel)?.youtube_chat.clone()
    }

    fn set_youtube_chat(&self, channel: &str, chat: &str) {
        if let Some(reader) = self.readers.lock().iter_mut().find(|r| r.source.channel == channel) {
            reader.youtube_chat = Some(chat.into());
        }
    }

    /// Reads the chats of these channels and stops reading all others.
    pub fn follow(self: &Arc<Self>, channels: &[Channel], broadcast_chats: &[(String, String)], vault: &Arc<Vault>, platforms: &Arc<Platforms>) {
        let wanted: Vec<_> = channels
            .iter()
            .filter(|c| c.enabled)
            .filter_map(|c| {
                let running = broadcast_chats.iter().find(|(id, _)| *id == c.id).map(|(_, chat)| chat.as_str());
                Some((c, origin(c, vault, platforms, running)?))
            })
            .collect();
        let mut readers = self.readers.lock();
        let before = readers.len();
        readers.retain(|reader| {
            let keep = wanted.iter().any(|(c, origin)| c.id == reader.source.channel && c.name == reader.source.name && *origin == reader.origin);
            if !keep {
                reader.stop.store(true, Ordering::Relaxed);
            }
            keep
        });
        let mut changed = readers.len() != before;
        for (channel, origin) in wanted {
            if readers.iter().any(|r| r.source.channel == channel.id) {
                continue;
            }
            changed = true;
            let stop = Arc::new(AtomicBool::new(false));
            let source = Source {
                channel: channel.id.clone(),
                platform: channel.platform,
                name: channel.name.clone(),
                phase: Phase::Connecting,
                note: String::new(),
                writable: matches!(origin, Origin::Twitch | Origin::Youtube(_)),
            };
            readers.push(Reader { origin: origin.clone(), source, stop: stop.clone(), youtube_chat: None });
            let feed = Feed { chat: self.clone(), channel: channel.id.clone(), stop };
            let (vault, platforms, name) = (vault.clone(), platforms.clone(), channel.name.clone());
            let _ = thread::Builder::new().name("chat".into()).spawn(move || keep_reading(&feed, &origin, &name, &vault, &platforms));
        }
        drop(readers);
        if changed {
            self.emit("chat-sources", self.sources());
        }
    }

    pub fn send(&self, text: &str, channel: Option<&str>, platforms: &Platforms) -> Result<()> {
        let text = text.trim();
        let targets: Vec<_> = self
            .readers
            .lock()
            .iter()
            .filter(|r| r.source.writable && r.source.phase == Phase::Connected && channel.is_none_or(|id| id == r.source.channel))
            .map(|r| (r.source.name.clone(), r.source.platform, r.source.channel.clone()))
            .collect();
        if text.is_empty() {
            return Ok(());
        }
        if targets.is_empty() {
            return Err(anyhow!("no chat that sawthat can write to is connected"));
        }
        let failed: Vec<_> = thread::scope(|scope| {
            let sending: Vec<_> = targets
                .iter()
                .map(|(name, platform, id)| {
                    let work = scope.spawn(move || match platform {
                        Platform::Twitch => crate::platforms::twitch::send_chat(&platforms.twitch, text),
                        _ => youtube::send(self, id, platforms, text),
                    });
                    (name, work)
                })
                .collect();
            sending.into_iter().filter_map(|(name, work)| work.join().unwrap_or_else(|_| Err(anyhow!("it crashed"))).err().map(|e| format!("{name}: {e}"))).collect()
        });
        if failed.is_empty() { Ok(()) } else { Err(anyhow!("{}", failed.join(", "))) }
    }
}

fn keep_reading(feed: &Feed, origin: &Origin, name: &str, vault: &Vault, platforms: &Platforms) {
    let mut wait = Duration::from_secs(2);
    while !feed.is_stopped() {
        let started = Instant::now();
        let ended = match origin {
            Origin::Twitch => twitch::read(feed, &platforms.twitch),
            Origin::Youtube(chat) => youtube::read(feed, &platforms.youtube, chat.as_deref()),
            Origin::Kick(slug) => kick::read(feed, &platforms.client, slug),
            Origin::Rumble => rumble::read(feed, &platforms.client, vault.get(&vault::chat_address(&feed.channel)).unwrap_or_default().as_str()),
        };
        if feed.is_stopped() {
            return;
        }
        let note = ended.err().map_or("the connection was closed".into(), |e| {
            log::info!("the chat of {name} stopped: {e:#}");
            e.to_string()
        });
        feed.chat.enter(feed, Phase::Waiting, &note);
        if started.elapsed() > LONGEST_WAIT {
            wait = Duration::from_secs(2);
        }
        feed.wait(wait);
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn feed() -> Feed {
        Feed { chat: Chat::new(None), channel: "a".into(), stop: Arc::default() }
    }

    pub fn message(id: &str, text: &str) -> Message {
        Message { id: id.into(), platform: Platform::Twitch, name: "noah".into(), color: None, roles: vec![], parts: vec![Part::text(text)], paid: None }
    }

    #[test]
    fn the_chat_keeps_the_newest_messages_once() {
        let feed = feed();
        feed.add((0..KEPT + 5).map(|i| message(&i.to_string(), "hi")).collect());
        feed.add(vec![message("204", "hi")]);
        let kept = feed.chat.latest(usize::MAX);
        assert_eq!((kept.len(), kept[0].id.as_str(), feed.chat.version()), (KEPT, "5", 1));
        feed.remove(|m| m.id == "204");
        assert_eq!(feed.chat.latest(1)[0].id, "203");
    }
}
