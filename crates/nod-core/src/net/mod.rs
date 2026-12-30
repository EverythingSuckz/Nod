pub mod github;
pub mod mozilla;
pub mod push;
pub mod relays;
pub mod releases;

use anyhow::{anyhow, bail, Context, Result};
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const CONNECT_LIMIT: Duration = Duration::from_millis(3500);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(8);
const MESSAGE_MAX: usize = 256 * 1024;

pub(crate) struct Socket {
    inner: WebSocket<MaybeTlsStream<TcpStream>>,
    heard: Instant,
}

pub fn answers(url: &str) -> bool {
    Socket::open(url).map(Socket::close).is_ok()
}

pub(crate) enum Read {
    Text(String),
    Quiet,
}

fn reach(host: &str, port: u16) -> Result<TcpStream> {
    let mut places: Vec<SocketAddr> =
        (host, port).to_socket_addrs().context("its name could not be looked up")?.collect();
    // A broken IPv6 connection is more common than one that is needed.
    places.sort_by_key(SocketAddr::is_ipv6);
    let mut last = anyhow!("its name leads nowhere");
    for place in places.iter().take(3) {
        match TcpStream::connect_timeout(place, CONNECT_LIMIT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e.into(),
        }
    }
    Err(last)
}

impl Socket {
    pub fn open(url: &str) -> Result<Self> {
        let request = url.into_client_request()?;
        let host = request.uri().host().context("the address has no name in it")?.to_string();
        let secure = url.starts_with("wss://");
        let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
        let stream = reach(&host, port)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(HANDSHAKE_LIMIT))?;
        stream.set_write_timeout(Some(HANDSHAKE_LIMIT))?;
        let limits = WebSocketConfig::default().max_message_size(Some(MESSAGE_MAX)).max_frame_size(Some(MESSAGE_MAX));
        let (inner, _) =
            tungstenite::client_tls_with_config(request, stream, Some(limits), None).map_err(|e| anyhow!("{e}"))?;
        Ok(Self { inner, heard: Instant::now() })
    }

    pub fn send(&mut self, text: &str) -> Result<()> {
        Ok(self.inner.send(Message::text(text))?)
    }

    pub fn ping(&mut self) -> Result<()> {
        Ok(self.inner.send(Message::Ping(Vec::new().into()))?)
    }

    // A network that changed can leave a connection that looks open and carries nothing.
    pub fn silent_for(&self) -> Duration {
        self.heard.elapsed()
    }

    pub fn read(&mut self, limit: Duration) -> Result<Read> {
        let stream = match self.inner.get_ref() {
            MaybeTlsStream::Plain(stream) => stream,
            MaybeTlsStream::Rustls(stream) => stream.get_ref(),
            _ => bail!("unexpected kind of connection"),
        };
        stream.set_read_timeout(Some(limit))?;
        let read = self.inner.read();
        if read.is_ok() {
            self.heard = Instant::now();
        }
        match read {
            Ok(Message::Text(text)) => Ok(Read::Text(text.as_str().to_string())),
            Ok(Message::Close(_)) => bail!("it hung up"),
            Ok(_) => Ok(Read::Quiet),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Ok(Read::Quiet)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn close(mut self) {
        let _ = self.inner.close(None);
        let _ = self.inner.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_relay_cannot_fill_the_memory_with_one_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut relay = tungstenite::accept(listener.accept().unwrap().0).unwrap();
            for size in [100_000, 2_000_000] {
                let _ = relay.send(Message::text("x".repeat(size)));
            }
            let _ = relay.read();
        });
        let mut socket = Socket::open(&url).unwrap();
        let limit = Duration::from_secs(5);
        assert!(matches!(socket.read(limit), Ok(Read::Text(text)) if text.len() == 100_000));
        assert!(socket.read(limit).is_err());
    }
}
