// The little of Nostr that Nod needs. Relays carry sealed bytes and are not trusted.
use crate::{hex, random, unhex, Error, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use k256::schnorr::SigningKey;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const PASSING: u32 = 24641;
pub const KEPT: u32 = 30078;
pub const KEPT_NAME: &str = "nod";

pub const DEFAULT_RELAYS: [&str; 5] = [
    "wss://nos.lol",
    "wss://relay.primal.net",
    "wss://nostr.mom",
    "wss://relay.snort.social",
    "wss://bucket.coracle.social",
];
pub const MAX_RELAYS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub pubkey: String,
    pub created_at: u64,
    pub kind: u32,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Event(Event),
    Ready,
    Taken { id: String, ok: bool },
    Closed,
    Other,
}

// An address is 32 random bytes that only the two devices know, new for every request.
pub type Address = [u8; 32];

pub fn new_key() -> SigningKey {
    loop {
        if let Ok(key) = SigningKey::from_bytes(&random::<32>()) {
            return key;
        }
    }
}

fn event_id(event: &Event) -> [u8; 32] {
    let text = json!([0, event.pubkey, event.created_at, event.kind, event.tags, event.content]).to_string();
    Sha256::digest(text).into()
}

fn finish(key: &SigningKey, kind: u32, tags: Vec<Vec<String>>, body: &[u8], now: u64) -> Event {
    let mut event = Event {
        id: String::new(),
        pubkey: hex(&key.verifying_key().to_bytes()),
        created_at: now,
        kind,
        tags,
        content: STANDARD.encode(body),
        sig: String::new(),
    };
    let id = event_id(&event);
    let signature = key.sign_raw(&id, &random()).expect("a valid key always signs");
    event.id = hex(&id);
    event.sig = hex(&signature.to_bytes());
    event
}

pub fn to_address(address: &Address, body: &[u8], now: u64) -> Event {
    finish(&new_key(), PASSING, vec![vec!["p".into(), hex(address)]], body, now)
}

pub fn kept(key: &SigningKey, body: &[u8], now: u64) -> Event {
    finish(key, KEPT, vec![vec!["d".into(), KEPT_NAME.into()]], body, now)
}

impl Event {
    pub fn body(&self) -> Result<Vec<u8>> {
        STANDARD.decode(&self.content).map_err(|_| Error("not a Nod message"))
    }

    pub fn address(&self) -> Option<Address> {
        let tag = self.tags.iter().find(|tag| tag.first().is_some_and(|name| name == "p"))?;
        unhex(tag.get(1)?).ok()?.try_into().ok()
    }

    pub fn is_genuine(&self) -> bool {
        let check = || -> Option<bool> {
            let key = k256::schnorr::VerifyingKey::from_bytes(&unhex(&self.pubkey).ok()?).ok()?;
            let signature = k256::schnorr::Signature::try_from(unhex(&self.sig).ok()?.as_slice()).ok()?;
            let id = event_id(self);
            Some(hex(&id) == self.id && key.verify_raw(&id, &signature).is_ok())
        };
        check().unwrap_or(false)
    }
}

// Written from typed values, so the bytes do not depend on how the JSON library was built.
#[derive(Serialize)]
struct Filter<'a> {
    kinds: [u32; 1],
    #[serde(rename = "#p", skip_serializing_if = "Option::is_none")]
    addresses: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    authors: Option<[&'a str; 1]>,
    #[serde(rename = "#d", skip_serializing_if = "Option::is_none")]
    names: Option<[&'a str; 1]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
}

fn message(parts: impl Serialize) -> String {
    serde_json::to_string(&parts).expect("plain values always serialize")
}

pub fn publish(event: &Event) -> String {
    message(("EVENT", event))
}

pub fn listen(name: &str, addresses: &[Address]) -> String {
    let addresses = Some(addresses.iter().map(|a| hex(a)).collect());
    message(("REQ", name, Filter { kinds: [PASSING], addresses, authors: None, names: None, limit: None }))
}

pub fn ask_kept(name: &str, author: &str) -> String {
    let filter =
        Filter { kinds: [KEPT], addresses: None, authors: Some([author]), names: Some([KEPT_NAME]), limit: Some(1) };
    message(("REQ", name, filter))
}

pub fn hear(text: &str) -> Heard {
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(text) else { return Heard::Other };
    let word = |at: usize| parts.get(at).and_then(Value::as_str);
    match word(0) {
        Some("EVENT") => {
            parts.get(2).and_then(|event| Event::deserialize(event).ok()).map_or(Heard::Other, Heard::Event)
        }
        Some("EOSE") => Heard::Ready,
        Some("CLOSED") => Heard::Closed,
        Some("OK") => match (word(1), parts.get(2).and_then(Value::as_bool)) {
            (Some(id), Some(ok)) => Heard::Taken { id: id.to_string(), ok },
            _ => Heard::Other,
        },
        _ => Heard::Other,
    }
}

// A bare name, or with wss://. Plain ws:// is only for a relay on this same machine.
pub fn relay_address(text: &str) -> Result<String> {
    let bad = Error("that is not a relay address; it should look like wss://relay.example.com");
    let text = text.trim().trim_end_matches('/');
    let (secure, rest) = match (text.strip_prefix("wss://"), text.strip_prefix("ws://")) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ if text.contains("://") => return Err(bad),
        _ => (true, text),
    };
    let clean = !rest.is_empty()
        && rest.len() <= 200
        && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:/~%".contains(&b));
    let host = rest.split(['/', ':']).next().unwrap_or("");
    if !clean || host.is_empty() || (!secure && !matches!(host, "127.0.0.1" | "localhost")) {
        return Err(bad);
    }
    if secure && !host.contains('.') {
        return Err(bad);
    }
    Ok(format!("{}{}", if secure { "wss://" } else { "ws://" }, rest))
}

pub fn relay_short(address: &str) -> &str {
    address.strip_prefix("wss://").unwrap_or(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_match_the_published_vectors() {
        let all: Value = serde_json::from_str(include_str!("../../../protocol/vectors.json")).unwrap();
        let vectors = all["bip340"].as_array().unwrap();
        assert!(vectors.len() >= 3);
        for v in vectors {
            let get = |name: &str| unhex(&v[name].as_str().unwrap().to_lowercase()).unwrap();
            let key = SigningKey::from_bytes(&get("secret")).unwrap();
            assert_eq!(key.verifying_key().to_bytes().to_vec(), get("public"));
            let aux: [u8; 32] = get("aux").try_into().unwrap();
            let signature = key.sign_raw(&get("message"), &aux).unwrap();
            assert_eq!(signature.to_bytes().to_vec(), get("signature"));
        }
    }

    #[test]
    fn an_event_carries_its_body_and_proves_itself() {
        let event = to_address(&[3; 32], b"sealed", 1_766_480_000);
        assert!(event.is_genuine());
        assert_eq!(event.body().unwrap(), b"sealed");
        assert_eq!(event.address(), Some([3; 32]));
        let mut bent = event.clone();
        bent.content = STANDARD.encode(b"other");
        assert!(!bent.is_genuine());
        assert_ne!(event.pubkey, to_address(&[3; 32], b"sealed", 1).pubkey, "a new key every time");
        let round = json!(["EVENT", "s", event]).to_string();
        assert_eq!(hear(&round), Heard::Event(event));
    }

    #[test]
    fn what_a_relay_says_is_understood() {
        assert_eq!(hear(r#"["EOSE","s"]"#), Heard::Ready);
        assert_eq!(hear(r#"["OK","ab",true,""]"#), Heard::Taken { id: "ab".into(), ok: true });
        assert_eq!(hear(r#"["CLOSED","s","auth-required: x"]"#), Heard::Closed);
        for junk in ["", "{}", "[]", "[1]", r#"["EVENT","s",{}]"#, r#"["OK"]"#, r#"["NOTICE","hi"]"#] {
            assert_eq!(hear(junk), Heard::Other);
        }
    }

    #[test]
    fn a_typed_relay_address_is_tidied_and_checked() {
        assert_eq!(relay_address(" nos.lol/ ").unwrap(), "wss://nos.lol");
        assert_eq!(relay_address("wss://a.example/path").unwrap(), "wss://a.example/path");
        assert_eq!(relay_address("ws://127.0.0.1:7000").unwrap(), "ws://127.0.0.1:7000");
        for bad in ["", "ws://a.example", "https://a.example", "wss://", "wss://a b", "wss://x@y.z", "relay"] {
            assert!(relay_address(bad).is_err(), "{bad}");
        }
        for relay in DEFAULT_RELAYS {
            assert_eq!(relay_address(relay_short(relay)).unwrap(), relay);
        }
    }
}
