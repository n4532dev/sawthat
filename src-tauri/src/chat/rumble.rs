use std::collections::HashSet;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use reqwest::blocking::Client;
use reqwest::Url;
use serde_json::Value;

use super::{Feed, Message, Part, Phase};
use crate::settings::Platform;

const PAUSE: Duration = Duration::from_secs(4);

pub fn check_address(address: &str) -> Result<()> {
    let good = Url::parse(address).is_ok_and(|url| url.scheme() == "https" && matches!(url.host_str(), Some("rumble.com" | "www.rumble.com")) && url.path().contains("livestream-api"));
    if !good {
        bail!("that is not the live stream api address of a rumble account");
    }
    Ok(())
}

pub fn read(feed: &Feed, client: &Client, address: &str) -> Result<()> {
    let mut known = HashSet::new();
    while !feed.is_stopped() {
        // the address is a secret, so errors that name it must not get out
        let answer: Value = client.get(address).send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| {
            log::info!("rumble chat: {}", e.without_url());
            anyhow!("rumble did not answer")
        })?;
        let streams = answer["livestreams"].as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(stream) = streams.iter().find(|s| s["is_live"] == true) else {
            feed.chat.enter(feed, Phase::Waiting, "not live");
            feed.wait(Duration::from_secs(20));
            continue;
        };
        feed.connected();
        let messages = parse(&stream["chat"]);
        let ids: HashSet<_> = messages.iter().map(|m| m.id.clone()).collect();
        feed.add(messages.into_iter().filter(|m| !known.contains(&m.id)).collect());
        known = ids;
        feed.wait(PAUSE);
    }
    Ok(())
}

fn parse(chat: &Value) -> Vec<Message> {
    let mut messages: Vec<_> = ["recent_messages", "recent_rants"]
        .iter()
        .flat_map(|list| chat[list].as_array().map(Vec::as_slice).unwrap_or_default())
        .map(|m| {
            let text = |name: &str| m[name].as_str().unwrap_or_default();
            let said = Message {
                id: format!("{} {} {}", text("created_on"), text("username"), text("text")),
                platform: Platform::Rumble,
                name: text("username").into(),
                color: None,
                roles: vec![],
                parts: vec![Part::text(text("text"))],
                paid: m["amount_dollars"].as_f64().map(|dollars| format!("${dollars}")),
            };
            (text("created_on").to_string(), said)
        })
        .collect();
    messages.sort_by(|a, b| a.0.cmp(&b.0));
    messages.into_iter().map(|(_, message)| message).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_addresses_are_taken() {
        assert!(check_address("https://rumble.com/-livestream-api/get-data?key=abc").is_ok());
        assert!(check_address("https://rumble.com.evil.net/-livestream-api/get-data?key=abc").is_err());
        assert!(check_address("http://rumble.com/-livestream-api/get-data").is_err());
    }

    #[test]
    fn messages_and_rants_are_put_in_order() {
        let chat = serde_json::json!({
            "recent_messages": [{ "username": "b", "text": "two", "created_on": "2026-12-29T10:00:02+00:00" }, { "username": "a", "text": "one", "created_on": "2026-12-29T10:00:01+00:00" }],
            "recent_rants": [{ "username": "c", "text": "rant", "amount_dollars": 5, "created_on": "2026-12-29T10:00:01.5+00:00" }],
        });
        let messages = parse(&chat);
        assert_eq!(messages.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
        assert_eq!(messages[1].paid.as_deref(), Some("$5"));
    }
}
