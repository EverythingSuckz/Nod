use crate::ask::{ask, test_object, Asking};
use crate::audit::AuditLog;
use crate::devices::{Devices, LinkKeys, Phone};
use crate::net::push::{Pusher, Send as How};
use crate::net::relays::{FromRelays, Relays};
use crate::paths::Paths;
use crate::prompt::Status;
use crate::race::End;
use crate::settings::Settings;
use crate::store::{link_target, SecretStore};
use anyhow::{bail, ensure, Context, Result};
use nod_protocol::link::{Hello, Invite};
use nod_protocol::messages::{self, Facts, ToPhone};
use nod_protocol::nostr;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const CODE_LIFE: Duration = Duration::from_secs(300);
const TEST_LIMIT: Duration = Duration::from_secs(60);

pub struct Linking {
    pub invite: Invite,
    keys: LinkKeys,
    // Hangs up when dropped.
    _relays: Relays,
    addresses: Vec<String>,
    inbox: Receiver<FromRelays>,
    started: Instant,
    first: Option<Hello>,
    crowded: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkNews {
    Relays(usize),
    Answered { hello: Box<Hello>, number: String },
    // Two different phones answered. One of them is not the owner's, so neither is linked.
    TwoPhones,
    Expired,
}

impl Linking {
    pub fn start(settings: &Settings, pc: &str) -> Self {
        let keys = LinkKeys::generate();
        let addresses = settings.relays();
        let invite = Invite::new(&keys.key, &keys.sender, &addresses, pc);
        let (sender, inbox) = channel();
        let sender = Mutex::new(sender);
        let relays = Relays::start(&addresses, vec![nostr::listen("in", &[invite.meeting()])], move |said| {
            let _ = sender.lock().unwrap().send(said);
        });
        Self { invite, keys, _relays: relays, addresses, inbox, started: Instant::now(), first: None, crowded: false }
    }

    pub fn news(&mut self, limit: Duration) -> Option<LinkNews> {
        let until = Instant::now() + limit;
        loop {
            if self.first.is_none() && self.started.elapsed() >= CODE_LIFE {
                return Some(LinkNews::Expired);
            }
            let left = until.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left).ok()? {
                FromRelays::Up(count) => return Some(LinkNews::Relays(count)),
                FromRelays::Event(_, event) if event.address() == Some(self.invite.meeting()) => {
                    let Some(hello) = event.body().ok().and_then(|body| self.invite.open(&self.keys.key, &body).ok())
                    else {
                        continue;
                    };
                    match &self.first {
                        Some(first) if *first == hello => {}
                        Some(_) => {
                            self.crowded = true;
                            return Some(LinkNews::TwoPhones);
                        }
                        None => {
                            self.first = Some(hello.clone());
                            let number = self.invite.code(&hello);
                            return Some(LinkNews::Answered { hello: Box::new(hello), number });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn accept(mut self, paths: &Paths, store: &dyn SecretStore, pc: &str) -> Result<Phone> {
        ensure!(self.first.is_some(), "no phone has answered");
        while self.news(Duration::ZERO).is_some() {}
        ensure!(!self.crowded, "two phones answered the same code, so neither was linked");
        let Some(hello) = &self.first else { bail!("no phone has answered") };
        let phone = Phone::from_hello(hello, crate::now())?;
        self.keys.save(store, &phone.id)?;
        let replaced = Devices::change(paths, |devices| {
            let same = |other: &Phone| other.sign == phone.sign;
            let replaced: Vec<Phone> = devices.phones.iter().filter(|p| same(p)).cloned().collect();
            devices.phones.retain(|other| !same(other));
            devices.phones.push(phone.clone());
            Ok(replaced)
        })?;
        let _ = AuditLog::new(paths).event(crate::now(), "linked", &phone.name);
        let linked = ToPhone::Linked { pc: pc.to_string(), relays: self.addresses.clone() };
        let sealed = messages::seal_to_phone(&self.keys.key, &phone.link_key()?, &linked, b"")?;
        let how = How { ttl: 3600, urgent: true, topic: None };
        let told = Pusher::default().send(&self.keys.sender, &phone.push, &sealed, how);
        for old in replaced {
            say_unlinked(store, &old);
            store.delete(&link_target(&old.id))?;
        }
        told.map_err(|e| anyhow::anyhow!("{} is linked, but could not be told: {e}", phone.name))?;
        Ok(phone)
    }
}

// Only the side where the owner answers can accept. The listener can let go, and it ends when both have.
#[derive(Clone, Default)]
pub struct SharedLinking(Arc<Mutex<Option<Linking>>>);

impl SharedLinking {
    pub fn new(linking: Linking) -> Self {
        Self(Arc::new(Mutex::new(Some(linking))))
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn news(&self, limit: Duration) -> Option<Option<LinkNews>> {
        self.0.lock().unwrap().as_mut().map(|linking| linking.news(limit))
    }

    pub fn accept(self, paths: &Paths, store: &dyn SecretStore, pc: &str) -> Result<Phone> {
        let linking = self.0.lock().unwrap().take();
        linking.context("this link was already used or stopped")?.accept(paths, store, pc)
    }
}

// Only a commit that comes back signed marks a phone as working.
pub fn test_phone(
    paths: &Paths,
    store: &dyn SecretStore,
    id: &str,
    pc: &str,
    stop: Option<&AtomicBool>,
    watch: Option<&dyn Fn(&Status)>,
    mozilla: Option<String>,
) -> Result<()> {
    let (settings, devices) = (Settings::load(paths)?, Devices::load(paths)?);
    let Some(phone) = devices.phone(id).cloned() else { bail!("that phone is not linked") };
    let object = test_object(crate::now());
    let done = ask(Asking {
        paths,
        store,
        devices: &devices,
        relays: settings.relays(),
        object: &object,
        facts: Facts { program: Some("Nod".into()), ..Facts::default() },
        offer: None,
        pc: pc.to_string(),
        prompter: None,
        hold: Duration::ZERO,
        phones: vec![phone.clone()],
        open_lines: Vec::new(),
        note: None,
        limit: TEST_LIMIT,
        test: true,
        stop,
        watch,
        mozilla,
    });
    let works = match &done.end {
        End::Signed(_) => Some(true),
        End::TimedOut { waiting: false } => Some(false),
        _ => None,
    };
    if let Some(works) = works {
        Devices::change(paths, |devices| {
            devices.phones.iter_mut().filter(|phone| phone.id == id).for_each(|phone| phone.works = works);
            Ok(())
        })?;
    }
    match done.end {
        End::Signed(_) => Ok(()),
        End::Denied { .. } => bail!("it was denied on {}", phone.name),
        End::TimedOut { waiting: true } => bail!("{} showed the test, but nobody approved it", phone.name),
        End::TimedOut { waiting: false } => {
            bail!("{} did not answer; check that it is online and that Nod may show notifications", phone.name)
        }
        End::Nobody(reason) => bail!("{reason}"),
        End::Stopped => bail!("it was stopped"),
    }
}

pub fn say_unlinked(store: &dyn SecretStore, phone: &Phone) {
    let tell = || -> Result<()> {
        let keys = LinkKeys::load(store, &phone.id)?;
        let sealed = messages::seal_to_phone(&keys.key, &phone.link_key()?, &ToPhone::Unlinked, b"")?;
        let _ = Pusher::default().send_once(
            &keys.sender,
            &phone.push,
            &sealed,
            How { ttl: 7 * 24 * 3600, urgent: false, topic: None },
        );
        Ok(())
    };
    let _ = tell();
}
