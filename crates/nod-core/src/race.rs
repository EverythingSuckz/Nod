// Decides how a request ends. No threads and no sockets, so every order of events can be tested.
use crate::audit::DeviceNote;
use crate::prompt::{PhoneState, PromptAnswer, Status};
use nod_protocol::messages::WhichKey;
use nod_protocol::sshsig::{armor, envelope, verify, PublicKey};
use nod_protocol::unb64;
use std::time::Duration;

pub const REACH_LIMIT: Duration = Duration::from_secs(10);
const RELAY_GRACE: Duration = Duration::from_secs(6);

pub struct Lane {
    pub name: String,
    pub sign: PublicKey,
    pub batch: Option<PublicKey>,
}

impl Lane {
    fn key(&self, which: WhichKey) -> Option<&PublicKey> {
        match which {
            WhichKey::Sign => Some(&self.sign),
            WhichKey::Batch => self.batch.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LocalState {
    Off(String),
    Open,
    Denied,
    Signed,
}

struct PhoneLane {
    lane: Lane,
    state: PhoneState,
    over: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Pc,
    Phone(usize),
}

#[derive(Debug)]
pub enum Event {
    Local(PromptAnswer),
    Seen(usize),
    Answer { phone: usize, yes: bool, key: WhichKey, batch: bool, why: Option<String>, signature: Vec<u8> },
    Failed { phone: usize, reason: String },
    Unlinked(usize),
    Relays(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub by: Who,
    pub key: WhichKey,
    pub public: PublicKey,
    pub armored: String,
    pub batch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Signed(Signature),
    Denied { by: Who, reason: Option<String> },
    // `waiting` when a phone still shows the request and can approve it late.
    TimedOut { waiting: bool },
    Nobody(String),
    Stopped,
}

pub struct Race {
    message: Vec<u8>,
    limit: Duration,
    pc: Option<Lane>,
    local: LocalState,
    phones: Vec<PhoneLane>,
    relays: usize,
    note: Option<String>,
}

impl Race {
    pub fn new(message: &[u8], limit: Duration, pc: Option<Lane>, phones: Vec<Lane>) -> Self {
        let local = match &pc {
            Some(_) => LocalState::Open,
            None => LocalState::Off("this PC has no signing key".into()),
        };
        let phones =
            phones.into_iter().map(|lane| PhoneLane { lane, state: PhoneState::Ringing, over: false }).collect();
        Self { message: message.to_vec(), limit, pc, local, phones, relays: 0, note: None }
    }

    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = Some(note.into());
    }

    fn accept(&self, who: Who, lane: &Lane, key: WhichKey, raw: &[u8], batch: bool) -> Result<End, String> {
        let public = lane.key(key).ok_or("it signed with a key that is not on this PC's list")?;
        let sealed = envelope(public, raw).map_err(|e| e.to_string())?;
        verify(public, &sealed, &self.message).map_err(|_| "its signature does not match this commit")?;
        Ok(End::Signed(Signature { by: who, key, public: public.clone(), armored: armor(&sealed), batch }))
    }

    pub fn on(&mut self, event: Event) -> Option<End> {
        match event {
            Event::Local(answer) => {
                if self.local != LocalState::Open {
                    return None;
                }
                match answer {
                    PromptAnswer::Signed { signature } => {
                        let raw = unb64(&signature).unwrap_or_default();
                        match self.pc.as_ref().map(|lane| self.accept(Who::Pc, lane, WhichKey::Sign, &raw, false)) {
                            Some(Ok(end)) => {
                                self.local = LocalState::Signed;
                                return Some(end);
                            }
                            Some(Err(reason)) => self.local = LocalState::Off(reason),
                            None => {}
                        }
                    }
                    PromptAnswer::Deny { reason } => {
                        self.local = LocalState::Denied;
                        return Some(End::Denied { by: Who::Pc, reason });
                    }
                    PromptAnswer::Unavailable { reason } => self.local = LocalState::Off(reason),
                }
            }
            Event::Seen(at) => {
                if let Some(phone) = self.phones.get_mut(at).filter(|phone| !phone.over) {
                    phone.state = PhoneState::Seen;
                }
            }
            Event::Answer { phone, yes, key, batch, why, signature } => {
                if self.phones.get(phone).is_none_or(|lane| lane.over) {
                    return None;
                }
                if !yes {
                    self.phones[phone].state = PhoneState::Seen;
                    return Some(End::Denied { by: Who::Phone(phone), reason: why });
                }
                match self.accept(Who::Phone(phone), &self.phones[phone].lane, key, &signature, batch) {
                    Ok(end) => {
                        self.phones[phone].state = PhoneState::Seen;
                        return Some(end);
                    }
                    Err(reason) => self.fail(phone, reason),
                }
            }
            Event::Failed { phone, reason } => {
                // It may have arrived by an earlier try all the same.
                if self.phones.get(phone).is_some_and(|lane| lane.state != PhoneState::Seen) {
                    self.fail(phone, reason);
                }
            }
            Event::Unlinked(phone) => self.fail(phone, "it was unlinked on the phone".into()),
            Event::Relays(count) => self.relays = count,
        }
        self.nobody_left()
    }

    fn fail(&mut self, at: usize, reason: String) {
        if let Some(phone) = self.phones.get_mut(at) {
            phone.state = PhoneState::Failed(reason);
            phone.over = true;
        }
    }

    pub fn nobody_left(&self) -> Option<End> {
        let LocalState::Off(reason) = &self.local else { return None };
        if self.phones.iter().any(|phone| !phone.over) {
            return None;
        }
        let mut reasons = vec![reason.clone()];
        reasons.extend(self.phones.iter().filter_map(|phone| match &phone.state {
            PhoneState::Failed(why) => Some(format!("{}: {why}", phone.lane.name)),
            _ => None,
        }));
        Some(End::Nobody(reasons.join("; ")))
    }

    pub fn at(&mut self, elapsed: Duration) -> Option<End> {
        for phone in &mut self.phones {
            if phone.state == PhoneState::Ringing && elapsed >= REACH_LIMIT {
                phone.state = PhoneState::Unreached;
            }
        }
        (elapsed >= self.limit).then(|| End::TimedOut {
            waiting: self.phones.iter().any(|phone| !phone.over && phone.state == PhoneState::Seen),
        })
    }

    pub fn status(&self, elapsed: Duration) -> Status {
        let waiting_on_a_phone = self.phones.iter().any(|phone| !phone.over);
        let note = match (&self.note, waiting_on_a_phone && self.relays == 0 && elapsed >= RELAY_GRACE) {
            (Some(note), _) => Some(note.clone()),
            (None, true) => Some("No relay reachable. Still trying.".into()),
            (None, false) => None,
        };
        Status {
            phones: self.phones.iter().map(|phone| (phone.lane.name.clone(), phone.state.clone())).collect(),
            note,
        }
    }

    pub fn notes(&self, end: &End) -> Vec<DeviceNote> {
        let decided = |who: Who| match end {
            End::Signed(signature) if signature.by == who => Some("approved"),
            End::Denied { by, .. } if *by == who => Some("denied"),
            _ => None,
        };
        let mut notes = Vec::new();
        if let Some(pc) = &self.pc {
            let did = match (&self.local, decided(Who::Pc)) {
                (_, Some(did)) => did.to_string(),
                (LocalState::Off(reason), None) => reason.clone(),
                _ => "no answer".into(),
            };
            notes.push(DeviceNote { name: pc.name.clone(), did });
        }
        for (at, phone) in self.phones.iter().enumerate() {
            let did = match (&phone.state, decided(Who::Phone(at))) {
                (_, Some(did)) => did.to_string(),
                (PhoneState::Seen, None) => "shown, no answer".into(),
                (PhoneState::Ringing, None) => "rung".into(),
                (PhoneState::Unreached, None) => "not reached".into(),
                (PhoneState::Failed(reason), None) => reason.clone(),
            };
            notes.push(DeviceNote { name: phone.lane.name.clone(), did });
        }
        notes
    }

    pub fn is_over(&self, phone: usize) -> bool {
        self.phones.get(phone).is_none_or(|phone| phone.over)
    }

    pub fn name(&self, who: Who) -> String {
        match who {
            Who::Pc => self.pc.as_ref().map_or("this PC".into(), |lane| lane.name.clone()),
            Who::Phone(at) => self.phones.get(at).map_or("a phone".into(), |phone| phone.lane.name.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SoftKey;
    use nod_protocol::b64;

    const MESSAGE: &[u8] = b"tree abc\n\nThe commit\n";
    const LIMIT: Duration = Duration::from_secs(110);

    struct Set {
        pc: SoftKey,
        phone: SoftKey,
        spare: SoftKey,
        race: Race,
    }

    fn lane(name: &str, sign: &SoftKey, batch: Option<&SoftKey>) -> Lane {
        Lane { name: name.into(), sign: sign.public(), batch: batch.map(SoftKey::public) }
    }

    fn set() -> Set {
        let (pc, phone, spare) = (SoftKey::new(), SoftKey::new(), SoftKey::new());
        let race = Race::new(MESSAGE, LIMIT, Some(lane("PC", &pc, None)), vec![lane("Phone", &phone, Some(&spare))]);
        Set { pc, phone, spare, race }
    }

    fn yes(phone: usize, key: WhichKey, signature: Vec<u8>) -> Event {
        Event::Answer { phone, yes: true, key, batch: false, why: None, signature }
    }

    fn local(key: &SoftKey, message: &[u8]) -> Event {
        Event::Local(PromptAnswer::Signed { signature: b64(&key.sign(message)) })
    }

    #[test]
    fn the_first_valid_signature_wins_from_either_side() {
        let mut one = set();
        let Some(End::Signed(done)) = one.race.on(local(&one.pc, MESSAGE)) else { panic!() };
        assert_eq!((done.by, done.public.clone()), (Who::Pc, one.pc.public()));
        assert!(done.armored.starts_with("-----BEGIN SSH SIGNATURE-----"));

        let mut two = set();
        assert_eq!(two.race.on(Event::Seen(0)), None);
        let Some(End::Signed(done)) = two.race.on(yes(0, WhichKey::Batch, two.spare.sign(MESSAGE))) else { panic!() };
        assert_eq!((done.by, done.key), (Who::Phone(0), WhichKey::Batch));
    }

    #[test]
    fn a_signature_for_another_commit_or_by_another_key_counts_for_nothing() {
        let mut one = set();
        assert_eq!(one.race.on(yes(0, WhichKey::Sign, one.phone.sign(b"something else"))), None);
        assert!(
            matches!(&one.race.status(LIMIT).phones[0].1, PhoneState::Failed(why) if why.contains("does not match"))
        );
        assert_eq!(one.race.on(yes(0, WhichKey::Sign, one.phone.sign(MESSAGE))), None, "it had its turn");
        assert!(matches!(one.race.on(local(&one.pc, MESSAGE)), Some(End::Signed(_))), "the PC can still answer");

        let mut two = set();
        assert_eq!(two.race.on(yes(0, WhichKey::Sign, SoftKey::new().sign(MESSAGE))), None);
        let mut three = set();
        assert_eq!(three.race.on(yes(0, WhichKey::Sign, Vec::new())), None);
        let mut four = set();
        assert_eq!(four.race.on(yes(7, WhichKey::Sign, four.phone.sign(MESSAGE))), None, "no such phone");
        let mut five = set();
        assert_eq!(five.race.on(local(&five.phone, MESSAGE)), None, "the PC must use the PC's key");
    }

    #[test]
    fn a_no_from_anyone_ends_it() {
        let mut one = set();
        let deny = PromptAnswer::Deny { reason: Some("Not yet".into()) };
        assert_eq!(one.race.on(Event::Local(deny)), Some(End::Denied { by: Who::Pc, reason: Some("Not yet".into()) }));
        let mut two = set();
        let why = Some("Split it".to_string());
        let no = Event::Answer {
            phone: 0,
            yes: false,
            key: WhichKey::Sign,
            batch: false,
            why: why.clone(),
            signature: vec![],
        };
        let end = two.race.on(no).unwrap();
        assert_eq!(end, End::Denied { by: Who::Phone(0), reason: why });
        assert_eq!(two.race.notes(&end)[1].did, "denied");
    }

    #[test]
    fn a_pc_that_cannot_ask_leaves_it_to_the_phone_and_the_other_way_round() {
        let mut one = set();
        assert_eq!(one.race.on(Event::Local(PromptAnswer::Unavailable { reason: "no Hello".into() })), None);
        let end = one.race.on(Event::Failed { phone: 0, reason: "no internet".into() });
        assert_eq!(end, Some(End::Nobody("no Hello; Phone: no internet".into())));

        let mut two = set();
        assert_eq!(two.race.on(Event::Failed { phone: 0, reason: "no internet".into() }), None);
        assert_eq!(two.race.at(LIMIT), Some(End::TimedOut { waiting: false }));

        assert!(matches!(Race::new(MESSAGE, LIMIT, None, vec![]).nobody_left(), Some(End::Nobody(_))));
    }

    #[test]
    fn a_silent_phone_is_shown_as_not_reached_until_it_speaks() {
        let mut one = set();
        assert_eq!(one.race.at(Duration::from_secs(9)), None);
        assert_eq!(one.race.status(Duration::from_secs(1)).phones[0].1, PhoneState::Ringing);
        assert_eq!(one.race.at(Duration::from_secs(10)), None);
        assert_eq!(one.race.status(Duration::from_secs(10)).phones[0].1, PhoneState::Unreached);
        one.race.on(Event::Seen(0));
        assert_eq!(one.race.status(Duration::from_secs(11)).phones[0].1, PhoneState::Seen);
        one.race.on(Event::Failed { phone: 0, reason: "a second push was refused".into() });
        assert_eq!(one.race.status(Duration::from_secs(11)).phones[0].1, PhoneState::Seen);
        assert_eq!(one.race.at(LIMIT), Some(End::TimedOut { waiting: true }));
    }

    #[test]
    fn missing_relays_are_mentioned_only_when_a_phone_is_waited_for() {
        let mut one = set();
        assert_eq!(one.race.status(Duration::from_secs(1)).note, None);
        assert!(one.race.status(Duration::from_secs(7)).note.unwrap().contains("No relay"));
        one.race.on(Event::Relays(2));
        assert_eq!(one.race.status(Duration::from_secs(7)).note, None);
        let pc = SoftKey::new();
        let alone = Race::new(MESSAGE, LIMIT, Some(lane("PC", &pc, None)), vec![]);
        assert_eq!(alone.status(Duration::from_secs(20)).note, None);
    }
}
