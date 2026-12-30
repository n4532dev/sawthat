use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::socket::Socket;
use super::{Feed, Message, Part, Role};
use crate::settings::Platform;

const QUIET: Duration = Duration::from_secs(60);

/// Takes a name or the address of a channel page.
pub fn tidy_name(name: &str) -> String {
    let name = name.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    name.trim_start_matches('@').chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).collect::<String>().to_lowercase()
}

// kick has no public way to read a chat without a server of your own, so this reads what its website reads
pub fn read(feed: &Feed, client: &Client, name: &str) -> Result<()> {
    let response = client.get(format!("https://kick.com/api/v2/channels/{name}")).header("Accept", "application/json").send()?;
    if response.status() == StatusCode::NOT_FOUND {
        bail!("kick has no channel called {name}");
    }
    let channel: Value = response.error_for_status().map_err(|_| anyhow!("kick did not open the chat"))?.json()?;
    let (id, room) = (&channel["id"], &channel["chatroom"]["id"]);
    let ask = json!({ "client": { "id": uuid()?, "type": "web" }, "capabilities": { "accepted_providers": [{ "provider": "pusher" }] } });
    let answer: Value = client
        .post(format!("https://web.kick.com/api/v1/realtime/channels/{id}/chat/connection"))
        .json(&ask)
        .send()?
        .error_for_status()
        .map_err(|_| anyhow!("kick did not open the chat"))?
        .json()?;
    let access = &answer["data"]["connections"][0]["credentials"];
    let (Some(key), Some(cluster)) = (access["app_key"].as_str(), access["cluster"].as_str()) else { bail!("kick changed how its chat works") };
    let address = format!("wss://ws-{cluster}.pusher.com/app/{key}?protocol=7&client=sawthat&version={}", env!("CARGO_PKG_VERSION"));
    read_from(&address, &room.to_string(), feed)
}

fn uuid() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

fn read_from(address: &str, room: &str, feed: &Feed) -> Result<()> {
    let mut socket = Socket::open(address)?;
    let mut asked: Option<Instant> = None;
    while !feed.is_stopped() {
        let Some(message) = socket.next()? else {
            if socket.heard.elapsed() < QUIET {
                asked = None;
            } else if asked.is_none() {
                asked = Some(Instant::now());
                socket.send(&json!({ "event": "pusher:ping", "data": {} }))?;
            } else if asked.is_some_and(|at| at.elapsed() > Duration::from_secs(20)) {
                bail!("the chat went silent");
            }
            continue;
        };
        // the content is json inside of a string
        let data: Value = message["data"].as_str().and_then(|data| serde_json::from_str(data).ok()).unwrap_or_default();
        match message["event"].as_str().unwrap_or_default() {
            "pusher:connection_established" => socket.send(&json!({ "event": "pusher:subscribe", "data": { "auth": "", "channel": format!("chatrooms.{room}.v2") } }))?,
            "pusher_internal:subscription_succeeded" => feed.connected(),
            "pusher:ping" => socket.send(&json!({ "event": "pusher:pong", "data": {} }))?,
            "pusher:error" => {
                log::warn!("kick closed the chat: {}", message["data"]);
                bail!("kick closed the chat");
            }
            "App\\Events\\ChatMessageEvent" => feed.add(vec![parse(&data)]),
            "App\\Events\\MessageDeletedEvent" => feed.remove(|m| m.platform == Platform::Kick && data["message"]["id"] == m.id.as_str()),
            "App\\Events\\UserBannedEvent" => feed.remove(|m| m.platform == Platform::Kick && data["user"]["username"] == m.name.as_str()),
            "App\\Events\\ChatroomClearEvent" => feed.remove(|m| m.platform == Platform::Kick),
            _ => {}
        }
    }
    Ok(())
}

fn split_emotes(content: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = content;
    while let Some(start) = rest.find("[emote:") {
        let inside = &rest[start + 7..];
        let Some((id, (name, after))) = inside.split_once(':').and_then(|(id, left)| Some((id, left.split_once(']')?))) else { break };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        if start > 0 {
            parts.push(Part::text(&rest[..start]));
        }
        parts.push(Part { text: name.into(), image: Some(format!("https://files.kick.com/emotes/{id}/fullsize")) });
        rest = after;
    }
    if !rest.is_empty() {
        parts.push(Part::text(rest));
    }
    parts
}

fn parse(data: &Value) -> Message {
    let sender = &data["sender"];
    let badges = sender["identity"]["badges"].as_array().map(Vec::as_slice).unwrap_or_default();
    let roles = badges
        .iter()
        .filter_map(|b| match b["type"].as_str()? {
            "broadcaster" => Some(Role::Owner),
            "moderator" => Some(Role::Moderator),
            "vip" => Some(Role::Vip),
            "subscriber" | "founder" | "og" => Some(Role::Subscriber),
            "verified" => Some(Role::Verified),
            _ => None,
        })
        .collect();
    Message {
        id: data["id"].as_str().unwrap_or_default().into(),
        platform: Platform::Kick,
        name: sender["username"].as_str().unwrap_or_default().into(),
        color: sender["identity"]["color"].as_str().filter(|c| c.starts_with('#')).map(String::from),
        roles,
        parts: split_emotes(data["content"].as_str().unwrap_or_default()),
        paid: None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::thread;

    use super::super::socket::tests::talk;
    use super::super::tests::feed;
    use super::*;

    #[test]
    fn channel_names_can_be_pasted() {
        assert_eq!(tidy_name(" https://kick.com/Some_Name/ "), "some_name");
        assert_eq!(tidy_name("@noah-live"), "noah-live");
        assert_eq!(tidy_name(""), "");
    }

    #[test]
    fn emotes_are_cut_out_of_the_text() {
        let parts = split_emotes("gg [emote:37226:KEKW][emote:1:a] ok [emote:x:y]");
        assert_eq!(parts.iter().map(|p| (p.text.as_str(), p.image.is_some())).collect::<Vec<_>>(), [("gg ", false), ("KEKW", true), ("a", true), (" ok [emote:x:y]", false)]);
    }

    #[test]
    fn a_room_is_joined_and_read() {
        let event = |name: &str, data: Value| json!({ "event": name, "data": data.to_string() }).to_string();
        let said = json!({ "id": "k1", "content": "hello [emote:37226:KEKW]", "sender": { "username": "ABSI40", "identity": { "color": "#FFA600", "badges": [{ "type": "subscriber", "text": "Subscriber", "count": 2 }] } } });
        let (address, heard) = talk(vec![vec![
            event("pusher:connection_established", json!({ "socket_id": "1.2", "activity_timeout": 120 })),
            event("pusher_internal:subscription_succeeded", json!({})),
            event("App\\Events\\ChatMessageEvent", said),
        ]]);
        let feed = feed();
        thread::scope(|scope| {
            let reading = scope.spawn(|| read_from(&address, "668", &feed));
            assert!(heard.recv_timeout(Duration::from_secs(5)).unwrap().contains("chatrooms.668.v2"));
            for _ in 0..100 {
                if feed.chat.version() > 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            feed.stop.store(true, Ordering::Relaxed);
            reading.join().unwrap().unwrap();
        });
        let message = &feed.chat.latest(1)[0];
        assert_eq!((message.name.as_str(), message.color.as_deref(), message.roles.as_slice()), ("ABSI40", Some("#FFA600"), &[Role::Subscriber][..]));
    }

    #[test]
    #[ignore]
    fn a_real_kick_chat_can_be_read() {
        let feed = feed();
        let client = crate::uploads::transfer::client();
        thread::scope(|scope| {
            let reading = scope.spawn(|| read(&feed, &client, &std::env::var("SAWTHAT_KICK_CHANNEL").unwrap()));
            thread::sleep(Duration::from_secs(8));
            feed.stop.store(true, Ordering::Relaxed);
            reading.join().unwrap().unwrap();
        });
        let messages = feed.chat.latest(200);
        println!("{} messages", messages.len());
        assert!(messages.iter().all(|m| !m.name.is_empty() && !m.id.is_empty()) && !messages.is_empty());
    }
}
