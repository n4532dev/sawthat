use anyhow::{anyhow, bail, Result};
use reqwest::Method;
use serde_json::{json, Map, Value};

use super::{Account, Profile};
use crate::settings::{Category, Info};

pub fn profile(account: &Account) -> Result<Profile> {
    let answer = account.call(Method::GET, "users", &[], None)?;
    let user = &answer["data"][0];
    let text = |name: &str| user[name].as_str().map(String::from).ok_or_else(|| anyhow!("twitch did not say who signed in"));
    Ok(Profile::new(text("id")?, text("display_name")?))
}

pub fn stream_key(account: &Account) -> Result<String> {
    let id = account.profile()?.id;
    let answer = account.call(Method::GET, "streams/key", &[("broadcaster_id", &id)], None)?;
    answer["data"][0]["stream_key"].as_str().map(String::from).ok_or_else(|| anyhow!("twitch did not give out the stream key"))
}

pub fn categories(account: &Account, text: &str) -> Result<Vec<Category>> {
    let answer = account.call(Method::GET, "search/categories", &[("query", text), ("first", "20")], None)?;
    let found = answer["data"].as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(found.iter().filter_map(|c| Some(Category { id: c["id"].as_str()?.into(), name: c["name"].as_str()?.into() })).collect())
}

pub fn set_info(account: &Account, info: &Info, category: Option<&Category>) -> Result<()> {
    let mut change = Map::new();
    let title: String = info.title.trim().chars().take(140).collect();
    if !title.is_empty() {
        change.insert("title".into(), title.into());
    }
    if let Some(category) = category {
        change.insert("game_id".into(), category.id.clone().into());
    }
    let tags = tidy_tags(&info.tags);
    if !tags.is_empty() {
        change.insert("tags".into(), tags.into());
    }
    if change.is_empty() {
        return Ok(());
    }
    let id = account.profile()?.id;
    account.call(Method::PATCH, "channels", &[("broadcaster_id", &id)], Some(&Value::Object(change))).map(drop)
}

/// Twitch refuses the whole change when one tag has a space or a special character in it.
fn tidy_tags(tags: &[String]) -> Vec<String> {
    let mut tidy: Vec<String> = Vec::new();
    for tag in tags {
        let tag: String = tag.chars().filter(|c| c.is_alphanumeric()).take(25).collect();
        if !tag.is_empty() && !tidy.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
            tidy.push(tag);
        }
    }
    tidy.truncate(10);
    tidy
}

pub fn send_chat(account: &Account, text: &str) -> Result<()> {
    let id = account.profile()?.id;
    let answer = account.call(Method::POST, "chat/messages", &[], Some(&json!({ "broadcaster_id": id, "sender_id": id, "message": text })))?;
    let sent = &answer["data"][0];
    if sent["is_sent"] == false {
        bail!("{}", sent["drop_reason"]["message"].as_str().unwrap_or("twitch held the message back").to_lowercase());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::signed_in;
    use super::*;
    use crate::oauth::Login;

    #[test]
    fn a_change_only_has_what_was_filled_in() {
        let (account, asked) = signed_in(Login::Twitch, vec![(204, "", "")]);
        set_info(&account, &Info::default(), None).unwrap();
        let info = Info { title: " late night ".into(), tags: vec!["no commentary!".into(), "NoCommentary".into(), "  ".into()], ..Default::default() };
        set_info(&account, &info, Some(&Category { id: "263490".into(), name: "Rust".into() })).unwrap();
        let (head, body) = asked.recv().unwrap();
        assert!(head.starts_with("patch /channels?broadcaster_id=42 ") && head.contains("authorization: bearer token"));
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({ "title": "late night", "game_id": "263490", "tags": ["nocommentary"] }));
        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn a_message_that_was_held_back_is_an_error() {
        let (account, _asked) = signed_in(Login::Twitch, vec![
            (200, "", r#"{"data":[{"message_id":"a","is_sent":true}]}"#),
            (200, "", r#"{"data":[{"message_id":"","is_sent":false,"drop_reason":{"code":"msg_duplicate","message":"Your message is identical to the one you sent."}}]}"#),
        ]);
        send_chat(&account, "hello").unwrap();
        assert_eq!(send_chat(&account, "hello").unwrap_err().to_string(), "your message is identical to the one you sent.");
    }
}
