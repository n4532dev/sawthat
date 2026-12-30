use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::{fs, thread};

use anyhow::bail;

use super::transfer::{client, Chunks, Step, Temporary, CHUNK};
use super::*;

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

fn serve() -> (String, Files) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let files = Files::default();
    let shared = files.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            respond(stream, &shared);
        }
    });
    (address, files)
}

fn respond(stream: TcpStream, files: &Files) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let (method, target) = line.trim_end().rsplit_once(' ').unwrap().0.split_once(' ').unwrap();
    let (method, target) = (method.to_string(), target.to_string());
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") && headers != "\r\n" {
        reader.read_line(&mut headers).unwrap();
    }
    let headers = headers.to_lowercase();
    let length = headers.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |l| l.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();

    let mut files = files.lock();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut size = None;
    let (status, extra, answer) = if !headers.contains("authorization: ") {
        (401, "", String::new())
    } else {
        match (method.as_str(), query) {
            ("PROPFIND", _) => (207, "", String::new()),
            ("MKCOL", _) if path == "/dav/sawthat/" => (405, "", String::new()),
            ("MKCOL", _) => (201, "", String::new()),
            ("GET", "list-type=2&max-keys=1") => (200, "", String::new()),
            ("HEAD", _) => match files.get(path) {
                Some(file) => {
                    size = Some(file.len());
                    (200, "", String::new())
                }
                None => (404, "", String::new()),
            },
            ("POST", "uploads=") => (200, "", "<UploadId>up 1</UploadId>".into()),
            ("PUT", "") => {
                files.insert(path.into(), body);
                (201, "", String::new())
            }
            ("PUT", _) => {
                files.insert(query.split('&').next().unwrap().into(), body);
                (200, "ETag: \"tag\"\r\n", String::new())
            }
            ("POST", "uploadId=up%201") => {
                let count = String::from_utf8(body).unwrap().matches("<Part>").count();
                let whole = (1..=count).flat_map(|n| files.remove(&format!("partNumber={n}")).unwrap()).collect();
                files.insert(path.into(), whole);
                (200, "", String::new())
            }
            _ => (400, "", String::new()),
        }
    };
    let size = size.unwrap_or(answer.len());
    write!(reader.into_inner(), "HTTP/1.1 {status} x\r\n{extra}Content-Length: {size}\r\nConnection: close\r\n\r\n{answer}").unwrap();
}

/// Answers one request after another with what the test wrote down, and hands back what was asked.
pub fn script(answers: Vec<(u16, &'static str, &'static str)>) -> (String, Receiver<(String, Vec<u8>)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (asked, requests) = unbounded();
    thread::spawn(move || {
        for (status, extra, answer) in answers {
            let mut reader = BufReader::new(listener.accept().unwrap().0);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                reader.read_line(&mut head).unwrap();
            }
            let head = head.to_lowercase();
            let length = head.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |l| l.parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            asked.send((head, body)).unwrap();
            write!(reader.into_inner(), "HTTP/1.1 {status} x\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    (address, requests)
}

pub fn sample(name: &str, size: u64) -> (Upload, Vec<u8>) {
    let path = std::env::temp_dir().join(format!("sawthat-{}-{name}", std::process::id()));
    let bytes: Vec<u8> = (0..size).map(|i| (i * 31 >> 7) as u8).collect();
    fs::write(&path, &bytes).unwrap();
    (Upload { path, size, folders: vec!["clips".into(), "rust & co".into()], name: "raid é.mp4".into(), progress: Arc::default() }, bytes)
}

#[test]
fn webdav_keeps_older_files_and_sends_everything() {
    let (address, files) = serve();
    let account = webdav::Account { url: format!("{address}/dav/"), user: "noah".into(), password: "pass".into() };
    let client = client();
    account.test(&client).unwrap();
    let (file, bytes) = sample("webdav", 3_000_000);
    for _ in 0..2 {
        assert_eq!(webdav::upload(&account, &client, &file).unwrap().size, Some(file.size));
    }
    let files = files.lock();
    assert!(files["/dav/sawthat/clips/rust%20%26%20co/raid%20%C3%A9.mp4"] == bytes);
    assert!(files["/dav/sawthat/clips/rust%20%26%20co/raid%20%C3%A9%20%282%29.mp4"] == bytes);
    let _ = fs::remove_file(file.path);
}

#[test]
fn s3_puts_the_parts_back_together() {
    let (address, files) = serve();
    let account = s3::Account { endpoint: address, region: String::new(), bucket: "videos".into(), key_id: "id".into(), secret: "secret".into() };
    let client = client();
    account.test(&client).unwrap();
    let (file, bytes) = sample("s3", CHUNK * 2 + 12345);
    assert_eq!(s3::upload(&account, &client, &file).unwrap().size, Some(file.size));
    assert_eq!(file.progress.sent.load(Ordering::Relaxed), file.size);
    assert!(files.lock()["/videos/sawthat/clips/rust%20%26%20co/raid%20%C3%A9.mp4"] == bytes);
    let _ = fs::remove_file(file.path);
}

struct Flaky {
    received: Vec<u8>,
    calls: u32,
    always_down: bool,
}

impl Chunks for Flaky {
    fn put(&mut self, offset: u64, chunk: &[u8]) -> Result<Step> {
        self.calls += 1;
        assert_eq!(offset, self.received.len() as u64);
        if self.always_down {
            bail!(Temporary("down".into()));
        }
        if self.calls == 2 {
            self.received.extend(&chunk[..1000]);
            bail!(Temporary("cut off".into()));
        }
        self.received.extend(chunk);
        Ok(if chunk.len() as u64 == CHUNK { Step::Next(self.received.len() as u64) } else { Step::Done(Uploaded { size: None, url: String::new() }) })
    }

    fn resume(&mut self, _: u64) -> Result<Step> {
        Ok(Step::Next(self.received.len() as u64))
    }
}

#[test]
fn an_interrupted_upload_continues_where_the_server_stopped() {
    let (file, bytes) = sample("flaky", CHUNK * 2 + 5);
    let mut server = Flaky { received: Vec::new(), calls: 0, always_down: false };
    file.send(&mut server).unwrap();
    assert!(server.received == bytes);
    let _ = fs::remove_file(file.path);
}

#[test]
fn a_cancelled_upload_stops_instead_of_retrying() {
    let (file, _) = sample("cancel", 1000);
    let progress = file.progress.clone();
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        progress.stop.store(true, Ordering::Relaxed);
    });
    let mut server = Flaky { received: Vec::new(), calls: 0, always_down: true };
    assert!(file.send(&mut server).is_err());
    assert_eq!(server.calls, 1);
    canceller.join().unwrap();
    let _ = fs::remove_file(file.path);
}

#[test]
fn names_in_the_cloud_follow_the_title() {
    let item = |title: &str| Item {
        id: "a".into(),
        kind: Kind::Clip,
        path: "v:\\clips\\rust\\rust 2026-12-29 10-00-00.mp4".into(),
        title: title.into(),
        game: "rust".into(),
        created: 0,
        duration: 1.0,
        width: 2,
        height: 2,
        fps: 60,
        size: 1,
        favorite: false,
        tracks: vec![],
        edit: None,
        uploads: Default::default(),
    };
    assert_eq!(remote_name(&item("rust")), "rust 2026-12-29 10-00-00.mp4");
    assert_eq!(remote_name(&item("best raid: ever?")), "best raid ever.mp4");
}
