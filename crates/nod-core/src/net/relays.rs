use super::{Read, Socket};
use nod_protocol::nostr::{self, Event, Heard};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TURN: Duration = Duration::from_millis(40);
const PING_EVERY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 4_000 });
const GIVE_UP: Duration = Duration::from_millis(if cfg!(test) { 2_000 } else { 10_000 });
const RETRY: [u64; 4] = [500, 1500, 4000, 8000];

// The number is the relay it came from, except for Up, which says how many there are.
#[derive(Debug)]
pub enum FromRelays {
    Up(usize),
    Event(usize, Event),
    Taken(usize, String),
}

struct Shared {
    // Everything to be said, in order. A relay that connects late, or again, is told all of it.
    lines: Mutex<Vec<String>>,
    heard: Mutex<HashSet<String>>,
    up: AtomicUsize,
    stop: AtomicBool,
}

pub struct Relays {
    shared: Arc<Shared>,
}

type Out = Arc<dyn Fn(FromRelays) + Send + Sync>;

impl Relays {
    pub fn start(relays: &[String], first: Vec<String>, out: impl Fn(FromRelays) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            lines: Mutex::new(first),
            heard: Mutex::default(),
            up: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        let out: Out = Arc::new(out);
        for (at, relay) in relays.iter().enumerate() {
            let (relay, shared, out) = (relay.clone(), shared.clone(), out.clone());
            std::thread::spawn(move || keep(at, &relay, &shared, &out));
        }
        Self { shared }
    }

    pub fn say(&self, line: String) {
        self.shared.lines.lock().unwrap().push(line);
    }

    pub fn publish(&self, event: &Event) {
        self.say(nostr::publish(event));
    }

    pub fn up(&self) -> usize {
        self.shared.up.load(Ordering::SeqCst)
    }
}

impl Drop for Relays {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }
}

fn keep(at: usize, relay: &str, shared: &Shared, out: &Out) {
    let mut failures = 0;
    while !shared.stop.load(Ordering::SeqCst) {
        if let Ok(mut socket) = Socket::open(relay) {
            failures = 0;
            out(FromRelays::Up(shared.up.fetch_add(1, Ordering::SeqCst) + 1));
            let _ = talk(at, &mut socket, shared, out);
            out(FromRelays::Up(shared.up.fetch_sub(1, Ordering::SeqCst) - 1));
            if shared.stop.load(Ordering::SeqCst) {
                socket.close();
                return;
            }
        }
        let pause = Duration::from_millis(RETRY[usize::min(failures, RETRY.len() - 1)]);
        failures += 1;
        let started = Instant::now();
        while started.elapsed() < pause && !shared.stop.load(Ordering::SeqCst) {
            std::thread::sleep(TURN);
        }
    }
}

fn talk(at: usize, socket: &mut Socket, shared: &Shared, out: &Out) -> anyhow::Result<()> {
    let mut said = 0;
    let mut pinged = Instant::now();
    while !shared.stop.load(Ordering::SeqCst) {
        let new: Vec<String> = shared.lines.lock().unwrap()[said..].to_vec();
        for line in &new {
            socket.send(line)?;
        }
        said += new.len();
        if pinged.elapsed() >= PING_EVERY {
            socket.ping()?;
            pinged = Instant::now();
        }
        anyhow::ensure!(socket.silent_for() < GIVE_UP, "the relay went silent");
        let Read::Text(text) = socket.read(TURN)? else { continue };
        match nostr::hear(&text) {
            Heard::Event(event) => {
                // A relay may send anything. Only a genuine event uses up its id.
                if event.is_genuine() && shared.heard.lock().unwrap().insert(event.id.clone()) {
                    out(FromRelays::Event(at, event));
                }
            }
            Heard::Taken { id, ok: true } => out(FromRelays::Taken(at, id)),
            Heard::Closed => anyhow::bail!("the relay ended the subscription"),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeRelay;
    use std::sync::mpsc::{channel, Receiver};

    fn start(relays: &[String], first: Vec<String>) -> (Relays, Receiver<FromRelays>) {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        (Relays::start(relays, first, move |said| drop(sender.lock().unwrap().send(said))), receiver)
    }

    fn next_event(receiver: &Receiver<FromRelays>) -> Option<Event> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Ok(FromRelays::Event(_, event)) = receiver.recv_timeout(Duration::from_millis(100)) {
                return Some(event);
            }
        }
        None
    }

    #[test]
    fn a_message_arrives_once_though_every_relay_carries_it_and_one_is_dead() {
        let (one, two) = (FakeRelay::start(), FakeRelay::start());
        let relays = [one.url(), "ws://127.0.0.1:1".to_string(), two.url()];
        let address = [7u8; 32];
        let (listening, inbox) = start(&relays, vec![nostr::listen("in", &[address])]);
        let (talking, _outbox) = start(&relays, vec![]);
        let started = Instant::now();
        while (listening.up() < 2 || one.listeners() == 0 || two.listeners() == 0) && started.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(10));
        }
        talking.publish(&nostr::to_address(&address, b"hello", 100));
        assert_eq!(next_event(&inbox).unwrap().body().unwrap(), b"hello");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!inbox.try_iter().any(|said| matches!(said, FromRelays::Event(..))), "the second copy is dropped");
    }

    #[test]
    fn a_relay_that_comes_back_is_told_everything_again() {
        let relay = FakeRelay::start();
        let address = [9u8; 32];
        let (_listening, inbox) = start(&[relay.url()], vec![nostr::listen("in", &[address])]);
        let started = Instant::now();
        while relay.listeners() == 0 && started.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(10));
        }
        relay.hang_up();
        while relay.listeners() == 0 && started.elapsed().as_secs() < 8 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let (talking, _outbox) = start(&[relay.url()], vec![]);
        talking.publish(&nostr::to_address(&address, b"again", 100));
        assert_eq!(next_event(&inbox).unwrap().body().unwrap(), b"again");
    }

    #[test]
    fn a_connection_that_died_without_a_word_is_made_again() {
        let relay = FakeRelay::start();
        let address = [5u8; 32];
        let (_listening, inbox) = start(&[relay.url()], vec![nostr::listen("in", &[address])]);
        let started = Instant::now();
        while relay.listeners() == 0 && started.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(10));
        }
        relay.go_deaf();
        while relay.listeners() == 0 && started.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let (talking, _outbox) = start(&[relay.url()], vec![]);
        talking.publish(&nostr::to_address(&address, b"still there?", 100));
        assert_eq!(next_event(&inbox).unwrap().body().unwrap(), b"still there?");
    }

    #[test]
    fn a_forged_event_is_dropped() {
        let relay = FakeRelay::start();
        let address = [3u8; 32];
        let (_listening, inbox) = start(&[relay.url()], vec![nostr::listen("in", &[address])]);
        let started = Instant::now();
        while relay.listeners() == 0 && started.elapsed().as_secs() < 5 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let good = nostr::to_address(&address, b"real", 100);
        let forged = Event { content: nostr::to_address(&address, b"forged", 100).content, ..good.clone() };
        let (talking, _outbox) = start(&[relay.url()], vec![]);
        talking.publish(&forged);
        talking.publish(&good);
        assert_eq!(next_event(&inbox).unwrap().body().unwrap(), b"real");
    }
}
