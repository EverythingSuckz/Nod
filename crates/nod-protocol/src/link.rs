// Linking a phone. The QR code holds public keys and a secret that is good for one use.
use crate::hpke::{self, KeyPair};
use crate::messages::{frame, unframe, Push};
use crate::nostr::{relay_address, relay_short, Address, MAX_RELAYS};
use crate::sshsig::PublicKey;
use crate::{b64, random, unb64_exact, Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PREFIX: &str = "nod://link?";
const LINK: &[u8] = b"nod/2 link";
const NAME_MAX: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub key: [u8; 65],
    pub secret: [u8; 32],
    pub sender: [u8; 65],
    pub relays: Vec<String>,
    pub pc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub name: String,
    pub key: String,
    pub sign: String,
    pub batch: String,
    pub push: Push,
    pub mailbox: String,
}

fn percent(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    text.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn unpercent(text: &str) -> Result<String> {
    let bad = Error("the code is malformed");
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let digit = |b: Option<u8>| b.and_then(|b| (b as char).to_digit(16)).ok_or(bad);
        out.push((digit(bytes.next())? * 16 + digit(bytes.next())?) as u8);
    }
    String::from_utf8(out).map_err(|_| bad)
}

pub fn short_name(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    crate::object::visible(clean.trim()).chars().take(NAME_MAX).collect()
}

impl Invite {
    pub fn new(key: &KeyPair, sender: &KeyPair, relays: &[String], pc: &str) -> Self {
        Invite {
            key: key.public(),
            secret: random(),
            sender: sender.public(),
            relays: relays.to_vec(),
            pc: short_name(pc),
        }
    }

    pub fn text(&self) -> String {
        let relays: Vec<String> = self.relays.iter().map(|relay| percent(relay_short(relay))).collect();
        format!(
            "{PREFIX}v={}&k={}&s={}&u={}&r={}&n={}",
            crate::VERSION,
            b64(&self.key),
            b64(&self.secret),
            b64(&self.sender),
            relays.join(","),
            percent(&self.pc)
        )
    }

    pub fn parse(text: &str) -> Result<Self> {
        let bad = Error("the code is malformed");
        let rest = text.strip_prefix(PREFIX).ok_or(Error("this is not a Nod code"))?;
        let mut fields = std::collections::HashMap::new();
        for pair in rest.split('&') {
            let (name, value) = pair.split_once('=').ok_or(bad)?;
            if fields.insert(name, value).is_some() {
                return Err(bad);
            }
        }
        let field = |name: &str| fields.get(name).copied().ok_or(bad);
        if field("v")? != "2" {
            return Err(Error("this code needs another version of Nod"));
        }
        let relays: Vec<String> =
            field("r")?.split(',').map(|relay| relay_address(&unpercent(relay)?)).collect::<Result<_>>()?;
        if relays.len() > MAX_RELAYS {
            return Err(bad);
        }
        Ok(Invite {
            key: unb64_exact(field("k")?)?,
            secret: unb64_exact(field("s")?)?,
            sender: unb64_exact(field("u")?)?,
            relays,
            pc: short_name(&unpercent(field("n")?)?),
        })
    }

    // Where the phone's hello is sent. Only someone who has seen the code knows it.
    pub fn meeting(&self) -> Address {
        Sha256::new().chain_update(b"nod/2 meet").chain_update(self.secret).finalize().into()
    }

    // The phone's half: sealed so that a photo of the code does not reveal its keys.
    pub fn answer(&self, hello: &Hello) -> Result<Vec<u8>> {
        hpke::seal_psk(&self.key, &self.secret, LINK, LINK, b"", &frame(hello, b""))
    }

    pub fn open(&self, key: &KeyPair, sealed: &[u8]) -> Result<Hello> {
        let (hello, _): (Hello, _) = unframe(&hpke::open_psk(key, &self.secret, LINK, LINK, b"", sealed)?)?;
        hello.check()?;
        Ok(Hello { name: short_name(&hello.name), ..hello })
    }

    pub fn code(&self, hello: &Hello) -> String {
        let mut hash = Sha256::new();
        hash.update(b"nod/2 code");
        hash.update(self.key);
        hash.update(self.secret);
        for part in [&hello.key, &hello.sign, &hello.batch, &hello.mailbox] {
            hash.update((part.len() as u32).to_be_bytes());
            hash.update(part);
        }
        let digest = hash.finalize();
        let number = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes"));
        format!("{:06}", number % 1_000_000)
    }
}

impl Hello {
    fn check(&self) -> Result<()> {
        self.link_key()?;
        self.sign_key()?;
        self.batch_key()?;
        crate::unhex(&self.mailbox)
            .ok()
            .filter(|key| key.len() == 32)
            .ok_or(Error("the phone sent a malformed key"))?;
        self.push.check()
    }

    pub fn link_key(&self) -> Result<[u8; 65]> {
        let key: [u8; 65] = unb64_exact(&self.key)?;
        PublicKey::p256(&key).map(|_| key)
    }

    pub fn sign_key(&self) -> Result<PublicKey> {
        PublicKey::p256(&crate::unb64(&self.sign)?)
    }

    pub fn batch_key(&self) -> Result<PublicKey> {
        PublicKey::p256(&crate::unb64(&self.batch)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Hello {
        let key = || b64(&KeyPair::generate().public());
        Hello {
            name: "Nothing Phone (2)".into(),
            key: key(),
            sign: key(),
            batch: key(),
            push: Push {
                endpoint: "https://fcm.googleapis.com/fcm/send/x".into(),
                key: KeyPair::generate().public(),
                auth: [1; 16],
            },
            mailbox: "ab".repeat(32),
        }
    }

    fn invite() -> (KeyPair, Invite) {
        let key = KeyPair::generate();
        let relays: Vec<String> = crate::nostr::DEFAULT_RELAYS.iter().map(|r| r.to_string()).collect();
        let invite = Invite::new(&key, &KeyPair::generate(), &relays, "Alex's PC & co");
        (key, invite)
    }

    #[test]
    fn the_code_survives_the_camera() {
        let (_, invite) = invite();
        let text = invite.text();
        assert!(text.len() < 420, "{} is a lot for one QR code", text.len());
        assert_eq!(Invite::parse(&text), Ok(invite));
    }

    #[test]
    fn a_damaged_code_is_refused() {
        let (_, invite) = invite();
        let text = invite.text();
        for bad in [
            "https://example.com".to_string(),
            text.replace("v=2", "v=3"),
            text.replace("&n=", "&n=%"),
            text.replace("&r=", "&r=ws%3A%2F%2F10.0.0.1,"),
            text.replace("&s=", "&s=A"),
            format!("{text}&v=2"),
        ] {
            assert!(Invite::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn both_sides_agree_on_the_number_and_a_stranger_cannot() {
        let (key, invite) = invite();
        let phone = Invite::parse(&invite.text()).unwrap();
        let sent = hello();
        let got = invite.open(&key, &phone.answer(&sent).unwrap()).unwrap();
        assert_eq!(got, sent);
        assert_eq!(invite.code(&got), phone.code(&sent));
        assert_eq!(invite.code(&got).len(), 6);
        assert_eq!(invite.meeting(), phone.meeting());
        let guess = Invite { secret: [0; 32], ..phone };
        assert!(invite.open(&key, &guess.answer(&sent).unwrap()).is_err());
        assert_ne!(invite.code(&hello()), invite.code(&sent));
    }

    #[test]
    fn a_hello_with_a_bad_key_or_address_is_refused() {
        let (key, invite) = invite();
        for bad in [
            Hello { sign: b64(&[4; 65]), ..hello() },
            Hello { mailbox: "zz".into(), ..hello() },
            Hello { push: Push { endpoint: "http://10.0.0.1/".into(), ..hello().push }, ..hello() },
        ] {
            assert!(invite.open(&key, &invite.answer(&bad).unwrap()).is_err());
        }
    }
}
