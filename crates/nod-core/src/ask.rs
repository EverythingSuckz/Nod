use crate::asked::Asked;
use crate::audit::DeviceNote;
use crate::devices::{Devices, LinkKeys, Phone};
use crate::net::mozilla::{FromMozilla, Mozilla};
use crate::net::push::{PushError, Pusher, Send as How};
use crate::net::relays::{FromRelays, Relays};
use crate::paths::Paths;
use crate::prompt::{LocalPrompter, OpenPrompt, PromptAnswer, PromptRequest, Status};
use crate::race::{End, Event, Lane, Race, Who};
use crate::store::SecretStore;
use nod_protocol::chain::Offer;
use nod_protocol::messages::{self, Facts, Push, Request, ToPc, ToPhone};
use nod_protocol::nostr::{self, Address, KEPT};
use nod_protocol::object::Object;
use nod_protocol::{b64, hex, random};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TURN: Duration = Duration::from_millis(100);
const ADDRESS_LIMIT: Duration = Duration::from_millis(900);
const CARD_LIMIT: Duration = Duration::from_secs(8);
// How long the commit is held up, once decided, to tell the phones.
const GOODBYE_LIMIT: Duration = Duration::from_millis(900);

pub struct Asking<'a> {
    pub paths: &'a Paths,
    pub store: &'a dyn SecretStore,
    pub devices: &'a Devices,
    pub relays: Vec<String>,
    pub object: &'a Object,
    pub facts: Facts,
    pub offer: Option<Offer>,
    pub pc: String,
    pub prompter: Option<&'a dyn LocalPrompter>,
    pub hold: Duration,
    pub phones: Vec<Phone>,
    pub open_lines: Vec<(String, Address)>,
    pub note: Option<String>,
    pub limit: Duration,
    pub test: bool,
    pub stop: Option<&'a AtomicBool>,
    pub watch: Option<&'a dyn Fn(&Status)>,
    pub mozilla: Option<String>,
}

pub struct Finished {
    pub end: End,
    pub notes: Vec<DeviceNote>,
    pub by: Option<String>,
    pub line: Option<(String, Address)>,
}

enum Input {
    Local(PromptAnswer),
    Relays(FromRelays),
    Mozilla(FromMozilla),
    Pushed(usize, Result<(), PushError>),
}

struct Line {
    phone: Phone,
    keys: Arc<LinkKeys>,
    link_key: [u8; 65],
    id: messages::Id,
    reply: Address,
    listen: Option<Address>,
    relay: Option<usize>,
    card_by: Option<Instant>,
    looked: bool,
}

struct Session<'a> {
    ask: &'a Asking<'a>,
    race: Race,
    lines: Vec<Line>,
    relays: Option<Relays>,
    mozilla: Option<Mozilla>,
    back: Option<Push>,
    pusher: Arc<Pusher>,
    asked: Option<Asked>,
    to_me: Sender<Input>,
    started: Instant,
    at: u64,
}

fn lanes(ask: &Asking) -> (Option<Lane>, Vec<(Phone, Lane)>) {
    let pc = ask
        .prompter
        .and(ask.devices.pc.as_ref())
        .and_then(|pc| Some(Lane { name: ask.pc.clone(), sign: pc.sign_key().ok()?, batch: None }));
    let phones = ask
        .phones
        .iter()
        .filter_map(|phone| {
            let lane = Lane { name: phone.name.clone(), sign: phone.sign_key().ok()?, batch: phone.batch_key().ok() };
            Some((phone.clone(), lane))
        })
        .collect();
    (pc, phones)
}

pub fn ask(ask: Asking) -> Finished {
    let (to_me, inbox) = channel();
    let (pc, phones) = lanes(&ask);
    let (phones, phone_lanes): (Vec<Phone>, Vec<Lane>) = phones.into_iter().unzip();
    let mut race = Race::new(ask.object.raw(), ask.limit, pc, phone_lanes);
    if let Some(note) = &ask.note {
        race.set_note(note.clone());
    }
    let mut lines = Vec::new();
    for (at, phone) in phones.into_iter().enumerate() {
        let keys = LinkKeys::load(ask.store, &phone.id);
        let (keys, link_key) = match (keys, phone.link_key()) {
            (Ok(keys), Ok(link_key)) => (keys, link_key),
            (Err(e), _) | (_, Err(e)) => {
                race.on(Event::Failed { phone: at, reason: e.to_string() });
                (LinkKeys::generate(), [0; 65])
            }
        };
        let listen = ask.open_lines.iter().find(|(id, _)| *id == phone.id).map(|(_, listen)| *listen);
        lines.push(Line {
            phone,
            keys: Arc::new(keys),
            link_key,
            id: random(),
            reply: random(),
            listen,
            relay: None,
            card_by: None,
            looked: false,
        });
    }
    let session = Session {
        ask: &ask,
        race,
        lines,
        relays: None,
        mozilla: None,
        back: None,
        pusher: Arc::default(),
        asked: None,
        to_me,
        started: Instant::now(),
        at: crate::now(),
    };
    session.run(&inbox)
}

impl Session<'_> {
    fn run(mut self, inbox: &Receiver<Input>) -> Finished {
        let mut prompt: Option<Box<dyn OpenPrompt>> = None;
        let mut asked_here = self.ask.prompter.is_none();
        if self.ask.hold.is_zero() {
            prompt = self.ask_here();
            asked_here = true;
        }
        if !self.lines.is_empty() {
            self.connect();
        }
        let mut rung = self.lines.is_empty();
        let mut address_settled = false;
        let mut shown = Status::default();
        let mut end = self.race.nobody_left();
        while end.is_none() {
            let elapsed = self.started.elapsed();
            if !rung && (address_settled || elapsed >= ADDRESS_LIMIT) {
                let ids = self.lines.iter().map(|line| (line.phone.id.clone(), line.id)).collect();
                self.asked = Asked::keep(self.ask.paths, ids).ok();
                (0..self.lines.len()).for_each(|at| self.ring(at, true));
                rung = true;
            }
            if !asked_here && elapsed >= self.ask.hold {
                prompt = self.ask_here();
                asked_here = true;
            }
            self.give_up_on_cards();
            let status = self.race.status(elapsed);
            if status != shown {
                prompt.iter_mut().for_each(|prompt| prompt.update(&status));
                self.ask.watch.iter().for_each(|watch| watch(&status));
                shown = status;
            }
            end = self.race.at(self.started.elapsed()).or_else(|| self.race.nobody_left());
            if end.is_some() {
                break;
            }
            if self.ask.stop.is_some_and(|stop| stop.load(Ordering::SeqCst)) {
                end = Some(End::Stopped);
                break;
            }
            match inbox.recv_timeout(TURN) {
                Ok(Input::Local(answer)) => end = self.race.on(Event::Local(answer)),
                Ok(Input::Relays(said)) => end = self.hear_relays(said),
                Ok(Input::Mozilla(FromMozilla::Address(push))) => {
                    self.back = push;
                    address_settled = true;
                }
                Ok(Input::Mozilla(FromMozilla::Message(sealed))) => end = self.hear_any_phone(&sealed),
                Ok(Input::Pushed(at, result)) => end = self.pushed(at, result),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
        }
        let end = end.expect("the loop ends with an answer");
        prompt.iter_mut().for_each(|prompt| prompt.close());
        self.goodbye(&end, inbox);
        self.asked.take().into_iter().for_each(Asked::settle);
        let line = match &end {
            End::Signed(signature) => match signature.by {
                Who::Phone(at) => self.lines[at].listen.map(|listen| (self.lines[at].phone.id.clone(), listen)),
                Who::Pc => None,
            },
            _ => None,
        };
        let by = match &end {
            End::Signed(signature) => Some(self.race.name(signature.by)),
            End::Denied { by, .. } => Some(self.race.name(*by)),
            _ => None,
        };
        Finished { notes: self.race.notes(&end), by, line, end }
    }

    fn ask_here(&mut self) -> Option<Box<dyn OpenPrompt>> {
        let prompter = self.ask.prompter?;
        let request = PromptRequest {
            object: b64(self.ask.object.raw()),
            facts: self.ask.facts.clone(),
            pc: self.ask.pc.clone(),
            limit_secs: self.ask.limit.saturating_sub(self.started.elapsed()).as_secs().max(1),
            offer: self.ask.offer,
            status: Some(self.race.status(self.started.elapsed())),
        };
        let to_me = self.to_me.clone();
        match prompter.open(&request, Box::new(move |answer| drop(to_me.send(Input::Local(answer))))) {
            Ok(prompt) => Some(prompt),
            Err(e) => {
                let _ = self.to_me.send(Input::Local(PromptAnswer::Unavailable { reason: format!("{e:#}") }));
                None
            }
        }
    }

    fn connect(&mut self) {
        let replies: Vec<Address> = self.lines.iter().map(|line| line.reply).collect();
        let to_me = Mutex::new(self.to_me.clone());
        self.relays = Some(Relays::start(&self.ask.relays, vec![nostr::listen("in", &replies)], move |said| {
            let _ = to_me.lock().unwrap().send(Input::Relays(said));
        }));
        let to_me = self.to_me.clone();
        let out = move |said| drop(to_me.send(Input::Mozilla(said)));
        self.mozilla = Some(match &self.ask.mozilla {
            Some(service) => Mozilla::at(service, self.ask.paths, out),
            None => Mozilla::start(self.ask.paths, out),
        });
    }

    fn left(&self) -> u64 {
        self.ask.limit.saturating_sub(self.started.elapsed()).as_secs().max(1)
    }

    fn ring(&mut self, at: usize, first: bool) {
        if self.race.is_over(at) {
            return;
        }
        let line = &self.lines[at];
        let request = Request {
            id: line.id,
            at: self.at,
            ttl: self.ask.limit.as_secs().max(1),
            pc: self.ask.pc.clone(),
            facts: self.ask.facts.clone(),
            reply: line.reply,
            moz: self.back.clone(),
            relays: self.ask.relays.iter().map(|relay| nostr::relay_short(relay).to_string()).collect(),
            offer: self.ask.offer,
            test: self.ask.test,
            big: false,
        };
        let sealed = match messages::seal_request(&line.keys.key, &line.link_key, &request, self.ask.object.raw()) {
            Ok(sealed) => sealed,
            Err(e) => return drop(self.to_me.send(Input::Pushed(at, Err(PushError::Malformed(e.to_string()))))),
        };
        if let (true, Some(listen), Some(relays)) = (first, &line.listen, &self.relays) {
            relays.publish(&nostr::to_address(listen, &sealed, crate::now()));
        }
        let (keys, push, ttl) = (line.keys.clone(), line.phone.push.clone(), self.left());
        let (topic, pusher, to_me) = (b64(&line.id), self.pusher.clone(), self.to_me.clone());
        std::thread::spawn(move || {
            let result = pusher.send(&keys.sender, &push, &sealed, How { ttl, urgent: true, topic: Some(&topic) });
            let _ = to_me.send(Input::Pushed(at, result));
        });
    }

    fn pushed(&mut self, at: usize, result: Result<(), PushError>) -> Option<End> {
        let reason = match result {
            Ok(()) => return None,
            Err(PushError::Gone) if !self.lines[at].looked => {
                let line = &mut self.lines[at];
                line.looked = true;
                line.card_by = Some(Instant::now() + CARD_LIMIT);
                let ask = nostr::ask_kept(&format!("card{at}"), &line.phone.mailbox);
                self.relays.iter().for_each(|relays| relays.say(ask.clone()));
                return None;
            }
            Err(e) => e.to_string(),
        };
        self.race.on(Event::Failed { phone: at, reason })
    }

    fn give_up_on_cards(&mut self) {
        for at in 0..self.lines.len() {
            if self.lines[at].card_by.is_some_and(|by| Instant::now() >= by) {
                self.lines[at].card_by = None;
                self.race.on(Event::Failed { phone: at, reason: PushError::Gone.to_string() });
            }
        }
    }

    fn hear_relays(&mut self, said: FromRelays) -> Option<End> {
        match said {
            FromRelays::Up(count) => self.race.on(Event::Relays(count)),
            FromRelays::Event(_, event) if event.kind == KEPT => {
                let at = self.lines.iter().position(|line| line.phone.mailbox == event.pubkey)?;
                self.hear_phone(at, &event.body().ok()?)
            }
            FromRelays::Event(relay, event) => {
                let address = event.address()?;
                let at = self.lines.iter().position(|line| line.reply == address)?;
                self.lines[at].relay = Some(relay);
                self.hear_phone(at, &event.body().ok()?)
            }
            FromRelays::Taken(..) => None,
        }
    }

    fn hear_any_phone(&mut self, sealed: &[u8]) -> Option<End> {
        (0..self.lines.len()).find_map(|at| self.hear_phone(at, sealed))
    }

    fn hear_phone(&mut self, at: usize, sealed: &[u8]) -> Option<End> {
        let line = &mut self.lines[at];
        let (message, attached) = messages::open_from_phone(&line.keys.key, &line.link_key, sealed).ok()?;
        match message {
            ToPc::Seen { id, listen, want } if id == line.id => {
                line.listen = Some(listen);
                if want {
                    let Facts { files, lines, .. } = self.ask.facts.clone();
                    let object = ToPhone::Object { id, files, lines };
                    let sealed =
                        messages::seal_to_phone(&line.keys.key, &line.link_key, &object, self.ask.object.raw());
                    if let (Ok(sealed), Some(relays)) = (sealed, &self.relays) {
                        relays.publish(&nostr::to_address(&listen, &sealed, crate::now()));
                    }
                }
                self.race.on(Event::Seen(at))
            }
            ToPc::Answer { id, yes, key, batch, why } if id == line.id => {
                self.race.on(Event::Answer { phone: at, yes, key, batch, why, signature: attached })
            }
            ToPc::Card { at: made, push } => {
                self.new_address(at, made, push);
                None
            }
            ToPc::Unlinked { at: made } if made >= line.phone.linked_at => self.race.on(Event::Unlinked(at)),
            _ => None,
        }
    }

    fn new_address(&mut self, at: usize, made: u64, push: Push) {
        let line = &mut self.lines[at];
        if made <= line.phone.card_at || push.check().is_err() || push == line.phone.push {
            return;
        }
        (line.phone.push, line.phone.card_at) = (push.clone(), made);
        let id = line.phone.id.clone();
        let _ = Devices::change(self.ask.paths, |devices| {
            if let Some(phone) = devices.phones.iter_mut().find(|phone| phone.id == id) {
                (phone.push, phone.card_at) = (push, made);
            }
            Ok(())
        });
        if self.lines[at].card_by.take().is_some() {
            self.ring(at, false);
        }
    }

    fn goodbye(&mut self, end: &End, inbox: &Receiver<Input>) {
        let started = Instant::now();
        let mut unsent = HashMap::new();
        let mut pushes = 0;
        for (at, line) in self.lines.iter().enumerate().filter(|(at, _)| !self.race.is_over(*at)) {
            let mine = Who::Phone(at);
            let how = match end {
                End::Signed(signature) if signature.by == mine => messages::How::Received,
                End::Denied { by, .. } if *by == mine => messages::How::Received,
                End::Signed(_) => messages::How::Elsewhere,
                End::Denied { .. } => messages::How::Denied,
                End::TimedOut { .. } => continue,
                End::Nobody(_) | End::Stopped => messages::How::Gone,
            };
            let done = ToPhone::Done { id: line.id, how };
            let Ok(sealed) = messages::seal_to_phone(&line.keys.key, &line.link_key, &done, b"") else { continue };
            let live = self.relays.as_ref().filter(|relays| relays.up() > 0);
            if let (Some(listen), Some(relays)) = (&line.listen, live) {
                let event = nostr::to_address(listen, &sealed, crate::now());
                unsent.insert(event.id.clone(), line.relay);
                relays.publish(&event);
            }
            if how != messages::How::Received || line.listen.is_none() || live.is_none() {
                let (keys, push, topic) = (line.keys.clone(), line.phone.push.clone(), b64(&line.id));
                let (pusher, to_me) = (self.pusher.clone(), self.to_me.clone());
                pushes += 1;
                std::thread::spawn(move || {
                    let _ = pusher.send_once(
                        &keys.sender,
                        &push,
                        &sealed,
                        How { ttl: 600, urgent: false, topic: Some(&topic) },
                    );
                    let _ = to_me.send(Input::Pushed(at, Ok(())));
                });
            }
        }
        self.mozilla.iter().for_each(Mozilla::stop);
        while started.elapsed() < GOODBYE_LIMIT {
            let put_away = self.mozilla.as_ref().is_none_or(Mozilla::is_done);
            if unsent.is_empty() && pushes == 0 && put_away {
                break;
            }
            match inbox.recv_timeout(Duration::from_millis(20)) {
                // The phone may be on that one relay only, so another having it is not enough.
                Ok(Input::Relays(FromRelays::Taken(relay, id))) => {
                    unsent.retain(|sent, near| *sent != id || near.is_some_and(|near| near != relay));
                }
                Ok(Input::Pushed(..)) => pushes = usize::saturating_sub(pushes, 1),
                _ => {}
            }
        }
    }
}

// Tries a phone out: its author has an address that cannot exist, and it holds no files.
pub fn test_object(now: u64) -> Object {
    let who = format!("Nod <test@nod.invalid> {now} +0000");
    let text = format!(
        "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor {who}\ncommitter {who}\n\nTest from Nod\n\nThis is only a test. Nothing will be committed.\nRef {}\n",
        hex(&random::<4>())
    );
    nod_protocol::object::parse(text.as_bytes()).expect("it is a commit")
}
