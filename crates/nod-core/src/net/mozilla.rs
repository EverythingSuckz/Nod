// Mozilla's push service for Firefox is open to any program. The phone pushes its answer there.
use super::{Read, Socket};
use crate::fsutil;
use crate::paths::Paths;
use anyhow::{ensure, Context, Result};
use nod_protocol::hpke::KeyPair;
use nod_protocol::messages::Push;
use nod_protocol::{b64, hex, random, unb64, unb64_exact, webpush};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SERVICE: &str = "wss://push.services.mozilla.com/";
const TURN: Duration = Duration::from_millis(100);
const REPLY_LIMIT: Duration = Duration::from_secs(8);
const PING_EVERY: Duration = Duration::from_secs(60);
const SPARES: usize = 3;
const OLDEST_SECS: u64 = 20 * 24 * 3600;

// An address made earlier. Only one program uses it at a time: taking it removes it from the file.
#[derive(Clone, Serialize, Deserialize)]
struct Address {
    uaid: String,
    channel: String,
    endpoint: String,
    key: String,
    auth: String,
    made_at: u64,
}

impl Address {
    fn push(&self) -> Result<Push> {
        let push = Push { endpoint: self.endpoint.clone(), key: self.pair()?.public(), auth: unb64_exact(&self.auth)? };
        push.check()?;
        Ok(push)
    }

    fn pair(&self) -> Result<KeyPair> {
        Ok(KeyPair::from_bytes(&unb64(&self.key)?)?)
    }

    fn open(&self, data: &str) -> Result<Vec<u8>> {
        let auth: [u8; 16] = unb64_exact(&self.auth)?;
        Ok(webpush::decrypt(&self.pair()?, &auth, &unb64(data.trim_end_matches('='))?)?)
    }
}

struct Spares(PathBuf);

impl Spares {
    fn change<R>(&self, change: impl FnOnce(&mut Vec<Address>) -> R) -> Result<R> {
        let _held = fsutil::lock(&self.0)?;
        let mut all: Vec<Address> =
            std::fs::read(&self.0).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let result = change(&mut all);
        fsutil::write_atomic(&self.0, &serde_json::to_vec(&all)?)?;
        Ok(result)
    }

    fn take(&self) -> Option<Address> {
        let now = crate::now();
        self.change(|all| {
            all.retain(|one| now < one.made_at.saturating_add(OLDEST_SECS) && one.push().is_ok());
            all.pop()
        })
        .ok()
        .flatten()
    }

    fn put_back(&self, address: Address) {
        let _ = self.change(|all| {
            if all.len() < SPARES {
                all.push(address);
            }
        });
    }
}

fn channel_id() -> String {
    let mut bytes: [u8; 16] = random();
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let text = hex(&bytes);
    format!("{}-{}-{}-{}-{}", &text[..8], &text[8..12], &text[12..16], &text[16..20], &text[20..])
}

fn reply(socket: &mut Socket, kind: &str) -> Result<Value> {
    let started = Instant::now();
    while started.elapsed() < REPLY_LIMIT {
        let Read::Text(text) = socket.read(TURN)? else { continue };
        let value: Value = serde_json::from_str(&text)?;
        if value["messageType"] == kind {
            ensure!(value["status"].as_u64().unwrap_or(200) == 200, "the push service refused");
            return Ok(value);
        }
    }
    anyhow::bail!("the push service did not reply")
}

fn hello(socket: &mut Socket, uaid: &str) -> Result<String> {
    socket.send(&json!({ "messageType": "hello", "use_webpush": true, "uaid": uaid }).to_string())?;
    let value = reply(socket, "hello")?;
    Ok(value["uaid"].as_str().context("the push service gave no name")?.to_string())
}

fn register(socket: &mut Socket, uaid: String) -> Result<Address> {
    let channel = channel_id();
    socket.send(&json!({ "messageType": "register", "channelID": channel }).to_string())?;
    let value = reply(socket, "register")?;
    let address = Address {
        uaid,
        channel,
        endpoint: value["pushEndpoint"].as_str().context("the push service gave no address")?.to_string(),
        key: b64(&KeyPair::generate().to_bytes()),
        auth: b64(&random::<16>()),
        made_at: crate::now(),
    };
    address.push()?;
    Ok(address)
}

pub struct Mozilla {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Drop for Mozilla {
    fn drop(&mut self) {
        self.stop();
    }
}

pub enum FromMozilla {
    Address(Option<Push>),
    Message(Vec<u8>),
}

struct Work {
    service: String,
    spares: Spares,
    stop: Arc<AtomicBool>,
}

impl Mozilla {
    pub fn start(paths: &Paths, out: impl Fn(FromMozilla) + Send + 'static) -> Self {
        Self::at(SERVICE, paths, out)
    }

    pub fn at(service: &str, paths: &Paths, out: impl Fn(FromMozilla) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let work = Work { service: service.into(), spares: Spares(paths.spare_file()), stop: stop.clone() };
        let thread = std::thread::spawn(move || work.run(&out));
        Self { stop, thread }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn is_done(&self) -> bool {
        self.thread.is_finished()
    }
}

impl Work {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn run(&self, out: &dyn Fn(FromMozilla)) {
        let mut address = self.spares.take();
        let mut told = false;
        if let Some(push) = address.as_ref().and_then(|address| address.push().ok()) {
            out(FromMozilla::Address(Some(push)));
            told = true;
        }
        for pause in [0, 500, 3000, 8000, 15000] {
            std::thread::sleep(Duration::from_millis(pause));
            if self.stopped() {
                break;
            }
            let done = self.connect(&mut address, &mut told, out);
            if !told {
                out(FromMozilla::Address(None));
                told = true;
            }
            if done.is_ok() {
                break;
            }
        }
        if let Some(address) = address {
            self.spares.put_back(address);
        }
    }

    fn connect(&self, address: &mut Option<Address>, told: &mut bool, out: &dyn Fn(FromMozilla)) -> Result<()> {
        let mut socket = Socket::open(&self.service)?;
        let known = address.as_ref().map_or(String::new(), |address| address.uaid.clone());
        let uaid = hello(&mut socket, &known)?;
        if address.is_none() || uaid != known {
            // Replaced for next time, even if the phone has it already: the relays carry that answer.
            *address = None;
            let new = register(&mut socket, uaid)?;
            if !*told {
                out(FromMozilla::Address(new.push().ok()));
                *told = true;
            }
            *address = Some(new);
        }
        let mine = address.clone().context("no address")?;
        let mut pinged = Instant::now();
        while !self.stopped() {
            if pinged.elapsed() >= PING_EVERY {
                socket.ping()?;
                pinged = Instant::now();
            }
            let Read::Text(text) = socket.read(TURN)? else { continue };
            let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
            if value["messageType"] != "notification" {
                continue;
            }
            let update = json!({ "channelID": value["channelID"], "version": value["version"], "code": 100 });
            socket.send(&json!({ "messageType": "ack", "updates": [update] }).to_string())?;
            if value["channelID"] == mine.channel.as_str() {
                if let Some(plain) = value["data"].as_str().and_then(|data| mine.open(data).ok()) {
                    out(FromMozilla::Message(plain));
                }
            }
        }
        socket.close();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeMozilla;
    use std::sync::mpsc::{channel, Receiver};

    const SOON: Duration = Duration::from_secs(5);

    fn start(service: &FakeMozilla, paths: &Paths) -> (Mozilla, Receiver<FromMozilla>) {
        let (sender, receiver) = channel();
        (Mozilla::at(&service.url(), paths, move |said| drop(sender.send(said))), receiver)
    }

    fn address(inbox: &Receiver<FromMozilla>) -> Option<Push> {
        match inbox.recv_timeout(SOON) {
            Ok(FromMozilla::Address(push)) => push,
            _ => panic!("no address"),
        }
    }

    #[test]
    fn an_answer_comes_in_and_the_address_is_kept_for_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        let service = FakeMozilla::start();
        let (mozilla, inbox) = start(&service, &paths);
        let push = address(&inbox).unwrap();
        service.deliver(&push, b"first");
        assert!(matches!(inbox.recv_timeout(SOON), Ok(FromMozilla::Message(said)) if said == b"first"));
        drop(mozilla);

        let started = Instant::now();
        while !paths.spare_file().exists() || std::fs::read(paths.spare_file()).unwrap().len() < 10 {
            assert!(started.elapsed() < SOON);
            std::thread::sleep(Duration::from_millis(20));
        }
        let (_again, inbox) = start(&service, &paths);
        let same = address(&inbox).unwrap();
        assert_eq!(same, push, "no waiting for a new one");
        std::thread::sleep(Duration::from_millis(300));
        service.deliver(&same, b"second");
        assert!(matches!(inbox.recv_timeout(SOON), Ok(FromMozilla::Message(said)) if said == b"second"));

        // Taken, so a second request at the same moment gets one of its own.
        let (_other, inbox) = start(&service, &paths);
        assert_ne!(address(&inbox).unwrap().endpoint, push.endpoint);
    }

    #[test]
    fn a_service_that_cannot_be_reached_is_said_so_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (sender, inbox) = channel();
        let _mozilla =
            Mozilla::at("ws://127.0.0.1:1/", &Paths::in_dir(dir.path()), move |said| drop(sender.send(said)));
        assert!(address(&inbox).is_none());
    }

    #[test]
    fn channel_names_have_the_shape_the_service_expects() {
        let id = channel_id();
        assert_eq!(id.len(), 36);
        assert_eq!(id.as_bytes()[14], b'4');
        assert!(b"89ab".contains(&id.as_bytes()[19]));
    }
}
