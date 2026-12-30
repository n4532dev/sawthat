use anyhow::{anyhow, Result};
use reqwest::header::{CONTENT_RANGE, LOCATION, RANGE};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;

use super::oauth::Session;
use super::transfer::{check, refused, Chunks, Step, Temporary, Upload, Uploaded, CHUNK_TIME};

const FILES: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER: &str = "application/vnd.google-apps.folder";

#[derive(Deserialize)]
struct Folder {
    id: String,
}

#[derive(Deserialize)]
struct Folders {
    files: Vec<Folder>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Finished {
    size: Option<String>,
    web_view_link: Option<String>,
}

struct Transfer<'a> {
    file: &'a Upload,
    session: Session<'a>,
    address: String,
}

pub fn upload(mut session: Session, file: &Upload) -> Result<Uploaded> {
    let mut parent = "root".to_string();
    for name in ["sawthat"].into_iter().chain(file.folders.iter().map(String::as_str)) {
        parent = folder(&mut session, name, &parent)?;
    }
    let token = session.token()?;
    let response = session
        .client
        .post(UPLOAD)
        .query(&[("uploadType", "resumable"), ("fields", "size,webViewLink")])
        .bearer_auth(token)
        .header("X-Upload-Content-Type", "video/mp4")
        .header("X-Upload-Content-Length", file.size)
        .json(&json!({ "name": file.name, "parents": [parent] }))
        .send()?;
    let response = check(response)?;
    let address = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow!("google drive did not start the upload"))?.to_string();
    file.send(&mut Transfer { file, session, address })
}

fn folder(session: &mut Session, name: &str, parent: &str) -> Result<String> {
    let token = session.token()?;
    let quoted = name.replace('\\', "\\\\").replace('\'', "\\'");
    let query = format!("name = '{quoted}' and '{parent}' in parents and mimeType = '{FOLDER}' and trashed = false");
    let found: Folders = check(session.client.get(FILES).query(&[("q", query.as_str()), ("fields", "files(id)"), ("pageSize", "1")]).bearer_auth(&token).send()?)?.json()?;
    if let Some(folder) = found.files.into_iter().next() {
        return Ok(folder.id);
    }
    let body = json!({ "name": name, "mimeType": FOLDER, "parents": [parent] });
    let made: Folder = check(session.client.post(FILES).query(&[("fields", "id")]).bearer_auth(&token).json(&body).send()?)?.json()?;
    Ok(made.id)
}

fn read(response: reqwest::blocking::Response) -> Result<Step> {
    match response.status() {
        StatusCode::PERMANENT_REDIRECT => {
            let received = response.headers().get(RANGE).and_then(|v| v.to_str().ok()?.rsplit('-').next()?.parse::<u64>().ok());
            Ok(Step::Next(received.map_or(0, |last| last + 1)))
        }
        status if status.is_success() => {
            let done: Finished = response.json()?;
            Ok(Step::Done(Uploaded { size: done.size.and_then(|s| s.parse().ok()), url: done.web_view_link.unwrap_or_default() }))
        }
        StatusCode::NOT_FOUND | StatusCode::GONE => Err(Temporary("the upload expired".into()).into()),
        status => Err(refused(status, &response.text().unwrap_or_default())),
    }
}

impl Chunks for Transfer<'_> {
    fn put(&mut self, offset: u64, chunk: &[u8]) -> Result<Step> {
        let range = format!("bytes {offset}-{}/{}", offset + chunk.len() as u64 - 1, self.file.size);
        read(self.session.client.put(&self.address).header(CONTENT_RANGE, range).timeout(CHUNK_TIME).body(self.file.body(chunk)).send()?)
    }

    fn resume(&mut self, _: u64) -> Result<Step> {
        read(self.session.client.put(&self.address).header(CONTENT_RANGE, format!("bytes */{}", self.file.size)).body("").send()?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{sample, script};
    use super::super::transfer::{client, CHUNK};
    use super::*;
    use crate::vault::Vault;

    #[test]
    fn a_big_file_goes_up_in_parts() {
        let (address, asked) = script(vec![
            (308, "Range: bytes=0-20971519\r\n", ""),
            (503, "", ""),
            (308, "Range: bytes=0-20971549\r\n", ""),
            (200, "", r#"{"size":"20971620","webViewLink":"https://drive.google.com/file/x"}"#),
        ]);
        let (file, _) = sample("google", CHUNK + 100);
        let (vault, client) = (Vault::open("missing.dat".into()), client());
        let done = file.send(&mut Transfer { file: &file, session: Session::signed_in(&vault, &client), address }).unwrap();
        assert_eq!((done.size, done.url.as_str()), (Some(CHUNK + 100), "https://drive.google.com/file/x"));
        let ranges: Vec<_> = asked.iter().map(|(head, _)| head.lines().find_map(|l| l.strip_prefix("content-range: ").map(String::from)).unwrap()).collect();
        assert_eq!(ranges, ["bytes 0-20971519/20971620", "bytes 20971520-20971619/20971620", "bytes */20971620", "bytes 20971550-20971619/20971620"]);
        let _ = std::fs::remove_file(file.path);
    }
}
