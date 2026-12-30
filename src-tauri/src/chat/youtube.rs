use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use reqwest::Method;
use serde_json::Value;

use super::{Chat, Feed, Message, Part, Phase, Role};
use crate::platforms::{youtube, Account, Platforms, Refused};
use crate::settings::Platform;

const SOONEST: Duration = Duration::from_secs(5);
const LATEST: Duration = Duration::from_secs(15);
const NOT_LIVE: Duration = Duration::from_secs(180);
const REFUSED: Duration = Duration::from_secs(1800);

pub fn read(feed: &Feed, account: &Account, chat: Option<&str>) -> Result<()> {
    let ended = follow(feed, account, chat);
    if let Err(e) = &ended {
        let reason = e.downcast_ref::<Refused>().map_or("", |r| r.reason.as_str());
        // neither of these is over soon, and asking counts against the limit as well
        if ["quotaExceeded", "dailyLimitExceeded", "liveStreamingNotEnabled"].contains(&reason) {
            feed.chat.enter(feed, Phase::Waiting, &e.to_string());
            feed.wait(REFUSED);
        }
    }
    ended
}

fn follow(feed: &Feed, account: &Account, chat: Option<&str>) -> Result<()> {
    let chat = match chat {
        Some(chat) => chat.to_string(),
        None => match youtube::running_chat(account)? {
            Some(chat) => chat,
            None => {
                feed.chat.enter(feed, Phase::Waiting, "not live");
                feed.wait(NOT_LIVE);
                return Err(anyhow!("not live"));
            }
        },
    };
    feed.chat.set_youtube_chat(&feed.channel, &chat);

    let mut page = String::new();
    // every question counts against a daily limit that all users share, so a quiet chat is asked less often
    let mut wait = SOONEST;
    while !feed.is_stopped() {
        let mut query = vec![("liveChatId", chat.as_str()), ("part", "id,snippet,authorDetails"), ("maxResults", "200")];
        if !page.is_empty() {
            query.push(("pageToken", &page));
        }
        let answer = match account.call(Method::GET, "liveChat/messages", &query, None) {
            Ok(answer) => answer,
            Err(e) => {
                if e.downcast_ref::<Refused>().is_some_and(|r| r.reason == "liveChatEnded") {
                    bail!("the stream has ended");
                }
                return Err(e);
            }
        };
        feed.connected();
        let items = answer["items"].as_array().map(Vec::as_slice).unwrap_or_default();
        for gone in items.iter().filter_map(|i| i["snippet"]["messageDeletedDetails"]["deletedMessageId"].as_str()) {
            feed.remove(|m| m.platform == Platform::Youtube && m.id == gone);
        }
        let messages: Vec<_> = items.iter().filter_map(parse).collect();
        wait = if messages.is_empty() { (wait * 3 / 2).min(LATEST) } else { SOONEST };
        feed.add(messages);
        page = answer["nextPageToken"].as_str().unwrap_or_default().into();
        feed.wait(wait.max(Duration::from_millis(answer["pollingIntervalMillis"].as_u64().unwrap_or(0))));
    }
    Ok(())
}

pub fn send(chat: &Chat, channel: &str, platforms: &Platforms, text: &str) -> Result<()> {
    let id = chat.youtube_chat(channel).ok_or_else(|| anyhow!("not live"))?;
    // youtube takes 200 characters at most
    youtube::send_chat(&platforms.youtube, &id, &text.chars().take(200).collect::<String>())
}

fn parse(item: &Value) -> Option<Message> {
    let (snippet, author) = (&item["snippet"], &item["authorDetails"]);
    let shown = snippet["displayMessage"].as_str().unwrap_or_default();
    let paid = ["superChatDetails", "superStickerDetails"].iter().find_map(|kind| snippet[kind]["amountDisplayString"].as_str()).map(String::from);
    let text = match snippet["type"].as_str()? {
        "textMessageEvent" | "newSponsorEvent" | "memberMilestoneChatEvent" | "membershipGiftingEvent" => shown,
        "superChatEvent" => snippet["superChatDetails"]["userComment"].as_str().unwrap_or_default(),
        "superStickerEvent" => snippet["superStickerDetails"]["superStickerMetadata"]["altText"].as_str().unwrap_or_default(),
        _ => return None,
    };
    let roles = [("isChatOwner", Role::Owner), ("isChatModerator", Role::Moderator), ("isChatSponsor", Role::Subscriber), ("isVerified", Role::Verified)];
    Some(Message {
        id: item["id"].as_str()?.into(),
        platform: Platform::Youtube,
        name: author["displayName"].as_str().unwrap_or_default().trim_start_matches('@').into(),
        color: None,
        roles: roles.into_iter().filter(|(flag, _)| author[flag] == true).map(|(_, role)| role).collect(),
        parts: vec![Part::text(text)],
        paid,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::thread;

    use super::super::tests::feed;
    use super::*;
    use crate::oauth::Login;
    use crate::platforms::tests::signed_in;

    #[test]
    fn messages_are_read_page_by_page_until_the_stream_ends() {
        let (account, asked) = signed_in(Login::Youtube, vec![
            (200, "", r#"{"nextPageToken":"p2","pollingIntervalMillis":10,"items":[
                {"id":"y1","snippet":{"type":"textMessageEvent","displayMessage":"hello"},"authorDetails":{"displayName":"@noah","isChatOwner":true,"isChatModerator":false}},
                {"id":"y2","snippet":{"type":"superChatEvent","displayMessage":"$5.00 from x: gg","superChatDetails":{"amountDisplayString":"$5.00","userComment":"gg"}},"authorDetails":{"displayName":"x"}},
                {"id":"y3","snippet":{"type":"tombstone"},"authorDetails":{}}]}"#),
            (403, "", r#"{"error":{"code":403,"message":"The live chat is no longer live.","errors":[{"reason":"liveChatEnded"}]}}"#),
        ]);
        let feed = feed();
        let ended = thread::scope(|scope| scope.spawn(|| read(&feed, &account, Some("c1"))).join().unwrap());
        assert_eq!(ended.unwrap_err().to_string(), "the stream has ended");
        let messages = feed.chat.latest(9);
        assert_eq!(messages.len(), 2);
        assert_eq!((messages[0].name.as_str(), messages[0].roles.as_slice()), ("noah", &[Role::Owner][..]));
        assert_eq!((messages[1].paid.as_deref(), messages[1].parts[0].text.as_str()), (Some("$5.00"), "gg"));
        assert!(!asked.recv().unwrap().0.contains("pagetoken"));
        assert!(asked.recv().unwrap().0.contains("pagetoken=p2"));
        assert!(!feed.stop.load(Ordering::Relaxed));
    }

    #[test]
    fn a_channel_that_may_not_stream_is_not_asked_again_soon() {
        let refused = r#"{"error":{"code":403,"message":"The user is not enabled for live streaming.","errors":[{"reason":"liveStreamingNotEnabled"}]}}"#;
        let (account, asked) = signed_in(Login::Youtube, vec![(403, "", refused), (403, "", refused)]);
        let feed = feed();
        thread::scope(|scope| {
            let reading = scope.spawn(|| read(&feed, &account, None));
            asked.recv().unwrap();
            thread::sleep(Duration::from_millis(500));
            assert!(!reading.is_finished());
            feed.stop.store(true, Ordering::Relaxed);
            assert!(reading.join().unwrap().is_err());
        });
        assert!(asked.try_recv().is_err());
    }
}
