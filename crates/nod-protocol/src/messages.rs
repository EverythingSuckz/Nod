use crate::chain::Offer;
use crate::hpke::{self, KeyPair};
use crate::nostr::Address;
use crate::{b64, unb64_exact, webpush, Error, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const TO_PHONE: &[u8] = b"nod/2 pc to phone";
const TO_PC: &[u8] = b"nod/2 phone to pc";

pub const MAX_OBJECT: usize = 24 * 1024;
pub const CLOCK_SLACK_SECS: u64 = 300;
const TEXT_MAX: usize = 100;
const PATH_MAX: usize = 200;
// What a request always names. The phone asks for the rest if the push has no room for them.
const FILES_FIRST: usize = 3;
// Next to the longest commit, still within what a relay takes.
const FILES_ROOM: usize = 16 * 1024;
const COUNTS_ROOM: usize = 24;

pub type Id = [u8; 16];

mod bytes {
    use super::*;

    pub fn serialize<S: Serializer, const N: usize>(value: &[u8; N], to: S) -> std::result::Result<S::Ok, S::Error> {
        to.serialize_str(&b64(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(from: D) -> std::result::Result<[u8; N], D::Error> {
        let text = String::deserialize(from)?;
        unb64_exact(&text).map_err(serde::de::Error::custom)
    }
}

fn no(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Push {
    #[serde(rename = "u")]
    pub endpoint: String,
    #[serde(rename = "k", with = "bytes")]
    pub key: [u8; 65],
    #[serde(rename = "a", with = "bytes")]
    pub auth: [u8; 16],
}

impl Push {
    pub fn check(&self) -> Result<()> {
        webpush::origin(&self.endpoint).map(|_| ())
    }
}

// The first of some files worth a warning, and how many there are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flagged {
    pub file: String,
    pub count: u32,
}

impl Flagged {
    pub fn of(files: &[&str]) -> Option<Self> {
        let file = files.first()?.to_string();
        Some(Self { file, count: u32::try_from(files.len()).unwrap_or(u32::MAX) })
    }
}

// What the PC says about a commit that the commit itself does not. The phone shows it apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facts {
    #[serde(rename = "by", skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    // Added and removed, for each of the files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<(u32, u32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<(u32, u32, u32)>,
    #[serde(rename = "bare", skip_serializing_if = "no")]
    pub parent_unsigned: bool,
    // Files that may hold a secret, and ones that change what GitHub runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<Flagged>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<Flagged>,
}

fn shorten(text: &mut String) {
    if text.len() > TEXT_MAX {
        let end = (0..=TEXT_MAX - 3).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
        text.truncate(end);
        text.push('\u{2026}');
    }
}

// Cut at the start, because the end of a path says the most.
fn shorten_path(path: &mut String) {
    if path.len() > PATH_MAX {
        let from = path.len() - PATH_MAX + 3;
        let start = (from..path.len()).find(|at| path.is_char_boundary(*at)).unwrap_or(path.len());
        path.replace_range(..start, "\u{2026}");
    }
}

impl Facts {
    fn keep_files(&mut self, count: usize) {
        self.files.truncate(count);
        self.lines.truncate(count);
    }

    // Cut to a size that always leaves room for the commit.
    pub fn trimmed(mut self) -> Self {
        for text in [&mut self.program, &mut self.repo, &mut self.branch].into_iter().flatten() {
            shorten(text);
        }
        self.files.iter_mut().for_each(shorten_path);
        for flagged in [&mut self.secret, &mut self.workflow].into_iter().flatten() {
            shorten_path(&mut flagged.file);
        }
        let mut room = FILES_ROOM;
        let fits = |file: &&String| {
            let size = serde_json::to_string(file).map_or(FILES_ROOM, |text| text.len()) + COUNTS_ROOM;
            let there = size <= room;
            room = room.saturating_sub(size);
            there
        };
        let count = self.files.iter().take_while(fits).count();
        self.keep_files(count);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    #[serde(with = "bytes")]
    pub id: Id,
    pub at: u64,
    pub ttl: u64,
    pub pc: String,
    #[serde(flatten)]
    pub facts: Facts,
    #[serde(with = "bytes")]
    pub reply: Address,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moz: Option<Push>,
    pub relays: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<Offer>,
    #[serde(default, skip_serializing_if = "no")]
    pub test: bool,
    // The commit did not fit, and waits for the phone to ask for it.
    #[serde(default, skip_serializing_if = "no")]
    pub big: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Received,
    Elsewhere,
    Denied,
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhichKey {
    Sign,
    Batch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ToPhone {
    Linked {
        pc: String,
        relays: Vec<String>,
    },
    Request(Box<Request>),
    Object {
        #[serde(with = "bytes")]
        id: Id,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<(u32, u32)>,
    },
    Done {
        #[serde(with = "bytes")]
        id: Id,
        how: How,
    },
    Unlinked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ToPc {
    Seen {
        #[serde(with = "bytes")]
        id: Id,
        #[serde(with = "bytes")]
        listen: Address,
        #[serde(default, skip_serializing_if = "no")]
        want: bool,
    },
    Answer {
        #[serde(with = "bytes")]
        id: Id,
        yes: bool,
        key: WhichKey,
        #[serde(default, skip_serializing_if = "no")]
        batch: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    Card {
        at: u64,
        push: Push,
    },
    Unlinked {
        at: u64,
    },
}

// A two-byte length, the message as JSON, then whatever bytes go with it.
pub fn frame(message: &impl Serialize, attached: &[u8]) -> Vec<u8> {
    let text = serde_json::to_vec(message).expect("messages are plain data");
    let size = u16::try_from(text.len()).expect("messages are short");
    [&size.to_be_bytes()[..], &text, attached].concat()
}

pub fn unframe<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<(T, Vec<u8>)> {
    let bad = Error("the message is malformed");
    let (size, rest) = bytes.split_at_checked(2).ok_or(bad)?;
    let size = u16::from_be_bytes([size[0], size[1]]) as usize;
    let (text, attached) = rest.split_at_checked(size).ok_or(bad)?;
    Ok((serde_json::from_slice(text).map_err(|_| bad)?, attached.to_vec()))
}

pub fn seal_to_phone(pc: &KeyPair, phone: &[u8], message: &ToPhone, attached: &[u8]) -> Result<Vec<u8>> {
    hpke::seal_auth(pc, phone, TO_PHONE, b"", &frame(message, attached))
}

pub fn open_from_pc(phone: &KeyPair, pc: &[u8], sealed: &[u8]) -> Result<(ToPhone, Vec<u8>)> {
    unframe(&hpke::open_auth(phone, pc, TO_PHONE, b"", sealed)?)
}

pub fn seal_to_pc(phone: &KeyPair, pc: &[u8], message: &ToPc, attached: &[u8]) -> Result<Vec<u8>> {
    hpke::seal_auth(phone, pc, TO_PC, b"", &frame(message, attached))
}

pub fn open_from_phone(pc: &KeyPair, phone: &[u8], sealed: &[u8]) -> Result<(ToPc, Vec<u8>)> {
    unframe(&hpke::open_auth(pc, phone, TO_PC, b"", sealed)?)
}

pub fn seal_request(pc: &KeyPair, phone: &[u8], request: &Request, object: &[u8]) -> Result<Vec<u8>> {
    let all = request.facts.files.len();
    let attached = |big: bool| if big { &[][..] } else { object };
    let message = |files: usize, big: bool| {
        let mut request = Request { big, ..request.clone() };
        request.facts.keep_files(files);
        ToPhone::Request(Box::new(request))
    };
    let fits = |files: usize, big: bool| {
        frame(&message(files, big), attached(big)).len() + hpke::OVERHEAD <= webpush::MAX_PLAIN
    };
    let big = !fits(all.min(FILES_FIRST), false);
    let counts: Vec<usize> = (0..=all).collect();
    let files = counts.partition_point(|files| fits(*files, big)).saturating_sub(1);
    seal_to_phone(pc, phone, &message(files, big), attached(big))
}

impl Request {
    // Whether the PC could still be waiting, allowing for clocks that disagree.
    pub fn is_current(&self, now: u64) -> bool {
        let latest = self.at.saturating_add(self.ttl).saturating_add(CLOCK_SLACK_SECS);
        now <= latest && self.at <= now.saturating_add(CLOCK_SLACK_SECS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            id: [1; 16],
            at: 1_766_480_000,
            ttl: 110,
            pc: "DESKTOP".into(),
            facts: Facts {
                program: Some("Claude Code".into()),
                repo: Some("my-app".into()),
                branch: Some("main".into()),
                files: vec!["src/client.ts".into()],
                lines: vec![(38, 12)],
                changed: Some((4, 38, 12)),
                parent_unsigned: true,
                secret: Some(Flagged { file: ".env".into(), count: 2 }),
                workflow: None,
            },
            reply: [2; 32],
            moz: Some(Push { endpoint: "https://push.example/x".into(), key: [4; 65], auth: [5; 16] }),
            relays: vec!["nos.lol".into()],
            offer: Some(Offer::run()),
            test: false,
            big: false,
        }
    }

    #[test]
    fn a_request_reaches_only_its_phone_and_keeps_every_field() {
        let (pc, phone, other) = (KeyPair::generate(), KeyPair::generate(), KeyPair::generate());
        let sealed = seal_request(&pc, &phone.public(), &request(), b"tree x").unwrap();
        let (message, object) = open_from_pc(&phone, &pc.public(), &sealed).unwrap();
        assert_eq!((message, object.as_slice()), (ToPhone::Request(Box::new(request())), b"tree x".as_slice()));
        assert!(open_from_pc(&other, &pc.public(), &sealed).is_err());
        assert!(open_from_phone(&phone, &pc.public(), &sealed).is_err(), "not usable the other way round");
    }

    #[test]
    fn a_commit_too_big_for_a_push_is_left_out() {
        let (pc, phone) = (KeyPair::generate(), KeyPair::generate());
        let mut long = request();
        let text = |c: &str| Some(c.repeat(5000));
        long.facts = Facts {
            program: text("p"),
            repo: text("r"),
            branch: text("\u{0D05}"),
            files: vec!["f".repeat(900); 9],
            secret: Flagged::of(&[&"s".repeat(900)]),
            workflow: Flagged::of(&[&"w".repeat(900)]),
            ..long.facts
        }
        .trimmed();
        long.relays = vec!["relay.primal.example.net".into(); 8];
        for (size, big) in [(1_500, false), (20_000, true)] {
            let sealed = seal_request(&pc, &phone.public(), &long, &vec![b'x'; size]).unwrap();
            assert!(sealed.len() <= webpush::MAX_PLAIN, "{}", sealed.len());
            let (ToPhone::Request(got), object) = open_from_pc(&phone, &pc.public(), &sealed).unwrap() else {
                panic!()
            };
            assert_eq!((got.big, object.len()), (big, if big { 0 } else { size }));
        }
    }

    #[test]
    fn a_push_names_as_many_files_as_it_has_room_for() {
        let (pc, phone) = (KeyPair::generate(), KeyPair::generate());
        let of = |count: usize| {
            let files = (0..count).map(|at| format!("crates/nod-core/src/part/file_{at}.rs")).collect();
            let lines = (0..count as u32).map(|at| (at, 1)).collect();
            Request { facts: Facts { files, lines, ..request().facts }.trimmed(), ..request() }
        };
        for (count, size, big) in [(20, 400, false), (5_000, 400, false), (5_000, 20_000, true)] {
            let whole = of(count);
            let sealed = seal_request(&pc, &phone.public(), &whole, &vec![b'x'; size]).unwrap();
            let (ToPhone::Request(got), _) = open_from_pc(&phone, &pc.public(), &sealed).unwrap() else { panic!() };
            let named = got.facts.files.len();
            assert_eq!((got.big, got.facts.lines.len()), (big, named));
            assert_eq!(got.facts.files, whole.facts.files[..named]);
            assert!(if count == 20 { named == 20 } else { named > 30 && named < whole.facts.files.len() }, "{named}");
        }
        let whole = of(5_000).facts;
        assert!(whole.files.len() > 200 && serde_json::to_string(&whole.files).unwrap().len() < FILES_ROOM);
    }

    #[test]
    fn a_long_path_keeps_its_end() {
        let facts =
            Facts { files: vec![format!("{}/\u{0D05}/File.kt", "deep/".repeat(90))], ..Facts::default() }.trimmed();
        assert!(facts.files[0].len() <= PATH_MAX);
        assert!(facts.files[0].starts_with('\u{2026}') && facts.files[0].ends_with("/\u{0D05}/File.kt"));
    }

    #[test]
    fn an_answer_carries_its_signature() {
        let (pc, phone) = (KeyPair::generate(), KeyPair::generate());
        let answer = ToPc::Answer { id: [1; 16], yes: true, key: WhichKey::Sign, batch: true, why: None };
        let sealed = seal_to_pc(&phone, &pc.public(), &answer, b"blob").unwrap();
        assert_eq!(open_from_phone(&pc, &phone.public(), &sealed).unwrap(), (answer, b"blob".to_vec()));
    }

    #[test]
    fn an_old_request_is_not_current() {
        let r = request();
        assert!(r.is_current(r.at) && r.is_current(r.at + 110 + 300) && r.is_current(r.at - 300));
        assert!(!r.is_current(r.at + 411) && !r.is_current(r.at - 301));
    }

    #[test]
    fn junk_does_not_become_a_message() {
        for junk in [&b""[..], b"\x00", b"\x00\x05{}", b"\x00\x02{}", b"\xff\xff"] {
            assert!(unframe::<ToPc>(junk).is_err());
        }
    }
}
