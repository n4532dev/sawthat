use anyhow::{anyhow, Result};
use chrono::{SecondsFormat, Utc};
use reqwest::Method;
use serde_json::{json, Value};

use super::{Account, Profile};
use crate::settings::Info;

const STREAM: &str = "sawthat";

pub struct Entrance {
    pub server: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Broadcast {
    pub channel: String,
    pub id: String,
    pub chat: String,
    scheduled: String,
}

fn text(value: &Value) -> Result<String> {
    value.as_str().map(String::from).ok_or_else(|| anyhow!("youtube sent an answer that makes no sense"))
}

pub fn profile(account: &Account) -> Result<Profile> {
    let answer = account.call(Method::GET, "channels", &[("part", "snippet"), ("mine", "true")], None)?;
    let channel = &answer["items"][0];
    if channel.is_null() {
        return Err(anyhow!("this google account has no youtube channel"));
    }
    Ok(Profile::new(text(&channel["id"])?, text(&channel["snippet"]["title"])?))
}

fn title(info: &Info, game: Option<&str>) -> String {
    let wanted = match info.title.trim() {
        "" => game.map_or("live".into(), |game| format!("{game} live")),
        title => title.to_string(),
    };
    // youtube takes no angle brackets in titles
    wanted.replace(['<', '>'], "").chars().take(100).collect()
}

fn entrance(stream: &Value) -> Result<(String, Entrance)> {
    let ingestion = &stream["cdn"]["ingestionInfo"];
    Ok((text(&stream["id"])?, Entrance { server: text(&ingestion["rtmpsIngestionAddress"])?, key: text(&ingestion["streamName"])? }))
}

/// The entrance is made once and used again for every stream.
fn find_entrance(account: &Account) -> Result<(String, Entrance)> {
    let answer = account.call(Method::GET, "liveStreams", &[("part", "id,snippet,cdn"), ("mine", "true"), ("maxResults", "50")], None)?;
    let known = answer["items"].as_array().and_then(|items| items.iter().find(|s| s["snippet"]["title"] == STREAM && s["cdn"]["ingestionType"] == "rtmp"));
    if let Some(stream) = known {
        return entrance(stream);
    }
    let body = json!({ "snippet": { "title": STREAM }, "cdn": { "ingestionType": "rtmp", "resolution": "variable", "frameRate": "variable" } });
    entrance(&account.call(Method::POST, "liveStreams", &[("part", "id,snippet,cdn")], Some(&body))?)
}

pub fn prepare(account: &Account, info: &Info, game: Option<&str>) -> Result<(Entrance, Broadcast)> {
    let (stream, entrance) = find_entrance(account)?;
    let body = json!({
        "snippet": { "title": title(info, game), "scheduledStartTime": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true) },
        "status": { "privacyStatus": info.privacy, "selfDeclaredMadeForKids": info.for_kids },
        "contentDetails": { "enableAutoStart": true, "enableAutoStop": true, "latencyPreference": "low", "monitorStream": { "enableMonitorStream": false } },
    });
    let made = account.call(Method::POST, "liveBroadcasts", &[("part", "id,snippet,status,contentDetails")], Some(&body))?;
    let id = text(&made["id"])?;
    account.call(Method::POST, "liveBroadcasts/bind", &[("id", &id), ("part", "id"), ("streamId", &stream)], None)?;
    let broadcast = Broadcast {
        channel: String::new(),
        id,
        chat: made["snippet"]["liveChatId"].as_str().unwrap_or_default().into(),
        scheduled: text(&made["snippet"]["scheduledStartTime"])?,
    };
    Ok((entrance, broadcast))
}

pub fn update(account: &Account, broadcast: &Broadcast, info: &Info) -> Result<()> {
    if info.title.trim().is_empty() {
        return Ok(());
    }
    let body = json!({ "id": broadcast.id, "snippet": { "title": title(info, None), "scheduledStartTime": broadcast.scheduled } });
    account.call(Method::PUT, "liveBroadcasts", &[("part", "snippet")], Some(&body)).map(drop)
}

pub fn end(account: &Account, broadcast: &Broadcast) -> Result<()> {
    account.call(Method::POST, "liveBroadcasts/transition", &[("broadcastStatus", "complete"), ("id", &broadcast.id), ("part", "id")], None).map(drop)
}

/// The chat of a stream that was started somewhere else.
pub fn running_chat(account: &Account) -> Result<Option<String>> {
    let answer = account.call(Method::GET, "liveBroadcasts", &[("part", "snippet"), ("broadcastStatus", "active"), ("broadcastType", "all")], None)?;
    Ok(answer["items"][0]["snippet"]["liveChatId"].as_str().map(String::from))
}

pub fn send_chat(account: &Account, chat: &str, text: &str) -> Result<()> {
    let body = json!({ "snippet": { "liveChatId": chat, "type": "textMessageEvent", "textMessageDetails": { "messageText": text } } });
    account.call(Method::POST, "liveChat/messages", &[("part", "snippet")], Some(&body)).map(drop)
}

#[cfg(test)]
mod tests {
    use super::super::tests::signed_in;
    use super::*;
    use crate::oauth::Login;
    use crate::settings::Privacy;

    #[test]
    fn the_first_stream_makes_its_own_entrance() {
        let (account, asked) = signed_in(Login::Youtube, vec![
            (200, "", r#"{"items":[{"id":"other","snippet":{"title":"obs"},"cdn":{"ingestionType":"rtmp"}}]}"#),
            (200, "", r#"{"id":"s1","cdn":{"ingestionInfo":{"rtmpsIngestionAddress":"rtmps://a.rtmps.youtube.com/live2","streamName":"abcd"}}}"#),
            (200, "", r#"{"id":"b1","snippet":{"liveChatId":"c1","scheduledStartTime":"2026-12-29T00:00:00Z"}}"#),
            (200, "", r#"{"id":"b1"}"#),
        ]);
        let info = Info { title: "<raid> night".into(), privacy: Privacy::Unlisted, ..Default::default() };
        let (entrance, broadcast) = prepare(&account, &info, Some("Rust")).unwrap();
        assert_eq!((entrance.server.as_str(), entrance.key.as_str()), ("rtmps://a.rtmps.youtube.com/live2", "abcd"));
        assert_eq!((broadcast.id.as_str(), broadcast.chat.as_str()), ("b1", "c1"));
        let asked: Vec<_> = asked.iter().collect();
        let made: Value = serde_json::from_slice(&asked[2].1).unwrap();
        assert_eq!((&made["snippet"]["title"], &made["status"]["privacyStatus"]), (&json!("raid night"), &json!("unlisted")));
        assert!(asked[3].0.starts_with("post /livebroadcasts/bind?id=b1&part=id&streamid=s1 ") && asked[3].0.contains("content-length: 0"));
    }

    #[test]
    fn an_empty_title_is_left_alone() {
        let (account, asked) = signed_in(Login::Youtube, vec![(200, "", "{}")]);
        let broadcast = Broadcast { channel: String::new(), id: "b1".into(), chat: String::new(), scheduled: "2026-12-29T00:00:00Z".into() };
        for title in ["", "raid 2"] {
            update(&account, &broadcast, &Info { title: title.into(), ..Default::default() }).unwrap();
        }
        assert!(asked.recv().unwrap().0.starts_with("put /livebroadcasts?part=snippet "));
        assert!(asked.recv().is_err());
    }
}
