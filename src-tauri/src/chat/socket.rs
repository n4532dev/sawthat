use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use serde_json::Value;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket};

const TICK: Duration = Duration::from_millis(500);

pub struct Socket {
    stream: WebSocket<MaybeTlsStream<TcpStream>>,
    pub heard: Instant,
}

impl Socket {
    pub fn open(address: &str) -> Result<Self> {
        let (stream, _) = tungstenite::connect(address)?;
        match stream.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp.set_read_timeout(Some(TICK))?,
            MaybeTlsStream::Rustls(tls) => tls.get_ref().set_read_timeout(Some(TICK))?,
            _ => {}
        }
        Ok(Self { stream, heard: Instant::now() })
    }

    /// The next message, or nothing when it stays quiet for a moment.
    pub fn next(&mut self) -> Result<Option<Value>> {
        match self.stream.read() {
            Ok(message) => {
                self.heard = Instant::now();
                match message {
                    Message::Text(text) => Ok(serde_json::from_str(&text).ok()),
                    Message::Close(reason) => bail!("the chat server hung up{}", reason.map(|r| format!(": {}", r.reason)).unwrap_or_default()),
                    _ => Ok(None),
                }
            }
            Err(Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) => {
                log::info!("chat connection: {e}");
                bail!("the connection to the chat was lost")
            }
        }
    }

    pub fn send(&mut self, value: &Value) -> Result<()> {
        Ok(self.stream.send(Message::text(value.to_string()))?)
    }
}

#[cfg(test)]
pub mod tests {
    use std::net::TcpListener;
    use std::thread;

    use crossbeam_channel::{unbounded, Receiver};

    use super::*;

    /// Says one list of messages to each connection, then keeps it open for a moment.
    pub fn talk(scripts: Vec<Vec<String>>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}", listener.local_addr().unwrap());
        let (said, heard) = unbounded();
        thread::spawn(move || {
            for script in scripts {
                let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
                let said = said.clone();
                thread::spawn(move || {
                    script.into_iter().for_each(|line| socket.send(Message::text(line)).unwrap());
                    while let Ok(message) = socket.read() {
                        let _ = said.send(message.to_string());
                    }
                });
            }
        });
        (address, heard)
    }
}
