use std::time::Duration;

use anyhow::{bail, Result};
use reqwest::Method;
use serde_json::{json, Value};

use super::socket::Socket;
use super::{Feed, Message, Part, Role};
use crate::platforms::Account;
use crate::settings::Platform;

const EVENTS: &str = "wss://eventsub.wss.twitch.tv/ws";

pub fn read(feed: &Feed, account: &Account) -> Result<()> {
    read_from(EVENTS, feed, account)
}

fn read_from(address: &str, feed: &Feed, account: &Account) -> Result<()> {
    let (mut socket, session) = greet(address, feed)?;
    let id = account.profile()?.id;
    for kind in ["channel.chat.message", "channel.chat.message_delete"] {
        let body = json!({
            "type": kind,
            "version": "1",
            "condition": { "broadcaster_user_id": id, "user_id": id },
            "transport": { "method": "websocket", "session_id": session.id },
        });
        account.call(Method::POST, "eventsub/subscriptions", &[], Some(&body))?;
    }
    feed.connected();

    while !feed.is_stopped() {
        let Some(message) = socket.next()? else {
            if socket.heard.elapsed() > session.silence {
                bail!("the chat went silent");
            }
            continue;
        };
        let payload = &message["payload"];
        match message["metadata"]["message_type"].as_str() {
            Some("notification") => match payload["subscription"]["type"].as_str() {
                Some("channel.chat.message") => feed.add(vec![parse(&payload["event"])]),
                Some("channel.chat.message_delete") => {
                    let id = payload["event"]["message_id"].as_str().unwrap_or_default();
                    feed.remove(|m| m.platform == Platform::Twitch && m.id == id);
                }
                _ => {}
            },
            // the subscriptions move along, the old connection closes once the new one is greeted
            Some("session_reconnect") => socket = greet(payload["session"]["reconnect_url"].as_str().unwrap_or_default(), feed)?.0,
            Some("revocation") => bail!("twitch ended access to the chat"),
            _ => {}
        }
    }
    Ok(())
}

struct Session {
    id: String,
    silence: Duration,
}

fn greet(address: &str, feed: &Feed) -> Result<(Socket, Session)> {
    let mut socket = Socket::open(address)?;
    while !feed.is_stopped() && socket.heard.elapsed() < Duration::from_secs(10) {
        let Some(message) = socket.next()? else { continue };
        if message["metadata"]["message_type"] == "session_welcome" {
            let session = &message["payload"]["session"];
            let silence = Duration::from_secs(session["keepalive_timeout_seconds"].as_u64().unwrap_or(10) + 10);
            return Ok((socket, Session { id: session["id"].as_str().unwrap_or_default().into(), silence }));
        }
    }
    bail!("twitch did not answer")
}

fn parse(event: &Value) -> Message {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let fragments = event["message"]["fragments"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut parts: Vec<_> = fragments
        .iter()
        .map(|f| Part { text: text(&f["text"]), image: f["emote"]["id"].as_str().map(|id| format!("https://static-cdn.jtvnw.net/emoticons/v2/{id}/static/dark/2.0")) })
        .collect();
    if parts.is_empty() {
        parts.push(Part::text(text(&event["message"]["text"])));
    }
    let badges = event["badges"].as_array().map(Vec::as_slice).unwrap_or_default();
    let roles = badges
        .iter()
        .filter_map(|b| match b["set_id"].as_str()? {
            "broadcaster" => Some(Role::Owner),
            "moderator" | "lead_moderator" => Some(Role::Moderator),
            "vip" => Some(Role::Vip),
            "subscriber" | "founder" => Some(Role::Subscriber),
            "partner" => Some(Role::Verified),
            _ => None,
        })
        .collect();
    Message {
        id: text(&event["message_id"]),
        platform: Platform::Twitch,
        name: text(&event["chatter_user_name"]),
        color: event["color"].as_str().filter(|c| !c.is_empty()).map(String::from),
        roles,
        parts,
        paid: event["cheer"]["bits"].as_u64().map(|bits| format!("{bits} bits")),
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::super::socket::tests::talk;
    use super::super::tests::feed;
    use super::*;
    use crate::oauth::Login;
    use crate::platforms::tests::signed_in;

    fn welcome(id: &str) -> String {
        json!({ "metadata": { "message_type": "session_welcome" }, "payload": { "session": { "id": id, "keepalive_timeout_seconds": 10 } } }).to_string()
    }

    fn said(id: &str, text: &str) -> String {
        json!({
            "metadata": { "message_type": "notification" },
            "payload": {
                "subscription": { "type": "channel.chat.message" },
                "event": {
                    "message_id": id, "chatter_user_name": "Noah", "color": "#90BCE0",
                    "badges": [{ "set_id": "moderator", "id": "1" }, { "set_id": "bits", "id": "100" }],
                    "message": { "text": text, "fragments": [{ "type": "text", "text": text, "emote": null }, { "type": "emote", "text": "Kappa", "emote": { "id": "25" } }] },
                },
            },
        })
        .to_string()
    }

    #[test]
    fn messages_arrive_and_the_connection_can_move() {
        let (moved, _) = talk(vec![vec![welcome("s1"), said("m2", "second")]]);
        let reconnect = json!({ "metadata": { "message_type": "session_reconnect" }, "payload": { "session": { "reconnect_url": moved } } }).to_string();
        let removed = json!({ "metadata": { "message_type": "notification" }, "payload": { "subscription": { "type": "channel.chat.message_delete" }, "event": { "message_id": "m0" } } }).to_string();
        let (address, _) = talk(vec![vec![welcome("s1"), said("m0", "bad"), said("m1", "first"), removed, reconnect]]);
        let (account, asked) = signed_in(Login::Twitch, vec![(202, "", "{}"), (202, "", "{}")]);

        let feed = feed();
        thread::scope(|scope| {
            let reading = scope.spawn(|| read_from(&address, &feed, &account));
            for _ in 0..100 {
                thread::sleep(Duration::from_millis(50));
                if feed.chat.latest(9).last().is_some_and(|m| m.id == "m2") {
                    break;
                }
            }
            feed.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            reading.join().unwrap().unwrap();
        });
        let messages = feed.chat.latest(9);
        assert_eq!(messages.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["m1", "m2"]);
        assert_eq!((messages[0].name.as_str(), messages[0].roles.as_slice()), ("Noah", &[Role::Moderator][..]));
        assert!(messages[0].parts[1].image.as_ref().unwrap().contains("/v2/25/"));
        let body: Value = serde_json::from_slice(&asked.recv().unwrap().1).unwrap();
        assert_eq!((&body["transport"]["session_id"], &body["condition"]["user_id"]), (&json!("s1"), &json!("42")));
    }
}
