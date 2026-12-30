use anyhow::Result;
use reqwest::StatusCode;
use serde_json::{json, Value};

use super::transfer::{check, encode_path, refused, Chunks, Step, Upload, Uploaded, CHUNK, CHUNK_TIME};
use crate::oauth::Session;

const SESSIONS: &str = "https://content.dropboxapi.com/2/files/upload_session";

struct Transfer<'a> {
    file: &'a Upload,
    session: Session<'a>,
    address: String,
    id: String,
}

pub fn upload(session: Session, file: &Upload) -> Result<Uploaded> {
    upload_to(SESSIONS, session, file)
}

fn upload_to(address: &str, session: Session, file: &Upload) -> Result<Uploaded> {
    let mut transfer = Transfer { file, session, address: address.into(), id: String::new() };
    let started: Value = check(transfer.call("start", json!({ "close": false }), &[])?)?.json()?;
    transfer.id = started["session_id"].as_str().unwrap_or_default().into();
    file.send(&mut transfer)
}

/// Headers can only carry ascii, so everything else has to be a json escape.
fn header(value: &Value) -> String {
    value.to_string().chars().fold(String::new(), |mut out, c| {
        if c.is_ascii() && c != '\x7f' {
            out.push(c);
        } else {
            c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| out.push_str(&format!("\\u{unit:04x}")));
        }
        out
    })
}

impl Transfer<'_> {
    fn call(&mut self, step: &str, arg: Value, chunk: &[u8]) -> Result<reqwest::blocking::Response> {
        let token = self.session.token()?;
        let request = self.session.client.post(format!("{}/{step}", self.address)).bearer_auth(token);
        Ok(request.header("Dropbox-API-Arg", header(&arg)).header("Content-Type", "application/octet-stream").timeout(CHUNK_TIME).body(self.file.body(chunk)).send()?)
    }
}

impl Chunks for Transfer<'_> {
    fn put(&mut self, offset: u64, chunk: &[u8]) -> Result<Step> {
        let cursor = json!({ "session_id": self.id, "offset": offset });
        let end = offset + chunk.len() as u64;
        let last = end == self.file.size;
        let response = if last {
            let commit = json!({ "path": format!("/{}", self.file.remote_path()), "mode": "add", "autorename": true, "mute": true });
            self.call("finish", json!({ "cursor": cursor, "commit": commit }), chunk)?
        } else {
            self.call("append_v2", json!({ "cursor": cursor, "close": false }), chunk)?
        };
        debug_assert!(last || chunk.len() as u64 == CHUNK);
        if response.status() == StatusCode::CONFLICT {
            let body = response.text()?;
            return match correct_offset(&body) {
                Some(offset) => Ok(Step::Next(offset)),
                None => Err(refused(StatusCode::CONFLICT, &body)),
            };
        }
        let response = check(response)?;
        if !last {
            return Ok(Step::Next(end));
        }
        let done: Value = response.json()?;
        let folder = done["path_display"].as_str().and_then(|p| p.rsplit_once('/')).map_or("", |(folder, _)| folder);
        Ok(Step::Done(Uploaded { size: done["size"].as_u64(), url: format!("https://www.dropbox.com/home/Apps/sawthat{}", encode_path(folder)) }))
    }
}

fn correct_offset(body: &str) -> Option<u64> {
    let error = &serde_json::from_str::<Value>(body).ok()?["error"];
    error["correct_offset"].as_u64().or_else(|| error["lookup_failed"]["correct_offset"].as_u64())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{sample, script};
    use super::super::transfer::client;
    use super::*;
    use crate::vault::Vault;

    #[test]
    fn a_big_file_goes_up_in_parts() {
        let (address, asked) = script(vec![
            (200, "", r#"{"session_id":"s1"}"#),
            (200, "", "null"),
            (503, "", ""),
            (409, "", r#"{"error":{".tag":"incorrect_offset","correct_offset":20971520}}"#),
            (200, "", r#"{"size":20971620,"path_display":"/clips/rust & co/raid.mp4"}"#),
        ]);
        let (file, _) = sample("dropbox", CHUNK + 100);
        let (vault, client) = (Vault::open("missing.dat".into()), client());
        let done = upload_to(&address, Session::signed_in(&vault, &client), &file).unwrap();
        assert_eq!(done.size, Some(CHUNK + 100));
        assert_eq!(done.url, "https://www.dropbox.com/home/Apps/sawthat/clips/rust%20%26%20co");
        let asked: Vec<_> = asked.iter().collect();
        assert_eq!(asked.iter().map(|(_, body)| body.len() as u64).collect::<Vec<_>>(), [0, CHUNK, 100, 100, 100]);
        assert!(asked[1].0.starts_with("post /append_v2") && asked[1].0.contains(r#""offset":0"#) && asked[1].0.contains("authorization: bearer token"));
        assert!(asked[4].0.starts_with("post /finish") && asked[4].0.contains(r#""autorename":true"#));
        let _ = std::fs::remove_file(file.path);
    }

    #[test]
    fn names_stay_readable_in_the_header() {
        let sent = header(&json!({ "path": "/pokémon 🎮" }));
        assert_eq!(sent, r#"{"path":"/pok\u00e9mon \ud83c\udfae"}"#);
        assert_eq!(serde_json::from_str::<Value>(&sent).unwrap()["path"], "/pokémon 🎮");
    }

    #[test]
    fn a_lost_answer_is_picked_up_from_the_right_place() {
        assert_eq!(correct_offset(r#"{"error":{".tag":"incorrect_offset","correct_offset":20971520}}"#), Some(20971520));
        assert_eq!(correct_offset(r#"{"error":{".tag":"lookup_failed","lookup_failed":{".tag":"incorrect_offset","correct_offset":7}}}"#), Some(7));
        assert_eq!(correct_offset(r#"{"error":{".tag":"not_found"}}"#), None);
    }
}
