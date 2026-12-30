use nod_protocol::hpke::KeyPair;
use nod_protocol::messages::Push;
use nod_protocol::webpush;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(12);
const TRIES: [u64; 3] = [0, 700, 2500];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PushError {
    Gone,
    Refused(u16),
    Unreachable,
    Malformed(String),
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PushError::Gone => write!(f, "its push address has expired; open Nod on the phone once"),
            PushError::Refused(code) => write!(f, "the push service answered {code}"),
            PushError::Unreachable => write!(f, "no internet, or the push service is down"),
            PushError::Malformed(why) => write!(f, "{why}"),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Send<'a> {
    pub ttl: u64,
    pub urgent: bool,
    // A later message with the same topic replaces one the phone has not received yet.
    pub topic: Option<&'a str>,
}

pub struct Pusher {
    agent: ureq::Agent,
}

impl Default for Pusher {
    fn default() -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(LIMIT)
            .redirects(0)
            .user_agent("Nod")
            .build();
        Self { agent }
    }
}

impl Pusher {
    fn once(&self, sender: &KeyPair, to: &Push, sealed: &[u8], how: Send) -> Result<(), PushError> {
        let malformed = |e: nod_protocol::Error| PushError::Malformed(e.to_string());
        let body = webpush::encrypt(&to.key, &to.auth, sealed).map_err(malformed)?;
        let proof = webpush::sender_header(sender, &to.endpoint, crate::now()).map_err(malformed)?;
        let mut request = self
            .agent
            .post(&to.endpoint)
            .set("Authorization", &proof)
            .set("TTL", &how.ttl.to_string())
            .set("Urgency", if how.urgent { "high" } else { "normal" })
            .set("Content-Encoding", "aes128gcm")
            .set("Content-Type", "application/octet-stream");
        if let Some(topic) = how.topic {
            request = request.set("Topic", topic);
        }
        match request.send_bytes(&body) {
            Ok(response) if response.status() < 300 => Ok(()),
            Ok(response) => Err(PushError::Refused(response.status())),
            Err(ureq::Error::Status(404 | 410, _)) => Err(PushError::Gone),
            Err(ureq::Error::Status(code, _)) => Err(PushError::Refused(code)),
            Err(ureq::Error::Transport(_)) => Err(PushError::Unreachable),
        }
    }

    pub fn send(&self, sender: &KeyPair, to: &Push, sealed: &[u8], how: Send) -> Result<(), PushError> {
        let mut last = PushError::Unreachable;
        for pause in TRIES {
            std::thread::sleep(Duration::from_millis(pause));
            match self.once(sender, to, sealed, how) {
                Err(e @ (PushError::Unreachable | PushError::Refused(429 | 500..=599))) => last = e,
                done => return done,
            }
        }
        Err(last)
    }

    pub fn send_once(&self, sender: &KeyPair, to: &Push, sealed: &[u8], how: Send) -> Result<(), PushError> {
        self.once(sender, to, sealed, how)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakePush;

    const HOW: Send = Send { ttl: 60, urgent: true, topic: Some("abc") };

    #[test]
    fn a_push_reaches_the_phone_sealed_and_with_its_headers() {
        let service = FakePush::start();
        let (phone, push) = service.subscribe();
        Pusher::default().send(&KeyPair::generate(), &push, b"sealed words", HOW).unwrap();
        let got = service.next().unwrap();
        assert_eq!(webpush::decrypt(&phone, &push.auth, &got.body).unwrap(), b"sealed words");
        for (name, value) in [("ttl", "60"), ("urgency", "high"), ("topic", "abc"), ("content-encoding", "aes128gcm")] {
            assert_eq!(got.headers.get(name).map(String::as_str), Some(value), "{name}");
        }
        assert!(got.headers["authorization"].starts_with("vapid t="));
    }

    #[test]
    fn a_dead_address_is_told_apart_from_a_passing_problem() {
        let service = FakePush::start();
        let (_phone, push) = service.subscribe();
        let sender = KeyPair::generate();
        service.answer_with(&[410]);
        assert_eq!(Pusher::default().send(&sender, &push, b"x", HOW), Err(PushError::Gone));
        service.answer_with(&[503]);
        assert_eq!(Pusher::default().send(&sender, &push, b"x", HOW), Ok(()), "it is tried again");
        service.answer_with(&[403]);
        assert_eq!(Pusher::default().send(&sender, &push, b"x", HOW), Err(PushError::Refused(403)));
        let nowhere = Push { endpoint: "ftp://example.com/x".into(), ..push };
        assert!(matches!(Pusher::default().send(&sender, &nowhere, b"x", HOW), Err(PushError::Malformed(_))));
    }
}
