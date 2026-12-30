// The phone's tests read the same file. NOD_WRITE_VECTORS=1 writes it again.
use nod_protocol::chain::{Batch, BatchKind, Offer};
use nod_protocol::hpke::KeyPair;
use nod_protocol::link::{Hello, Invite};
use nod_protocol::messages::{self, Facts, Flagged, How, Push, Request, ToPc, ToPhone, WhichKey};
use nod_protocol::object::{parse, visible};
use nod_protocol::sshsig::{armor, envelope, to_sign, PublicKey};
use nod_protocol::{b64, hex, nostr, unb64, webpush};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const WHO: &str = "Ada Lovelace <ada@example.com> 1766480000 +0530";

fn file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../protocol/vectors.json")
}

fn key(fill: u8) -> KeyPair {
    KeyPair::from_bytes(&[fill; 32]).unwrap()
}

fn commit(parent: Option<&str>, message: &str) -> Vec<u8> {
    let parent = parent.map(|id| format!("parent {id}\n")).unwrap_or_default();
    format!("tree {TREE}\n{parent}author {WHO}\ncommitter {WHO}\n\n{message}").into_bytes()
}

fn objects() -> Value {
    let id = "a".repeat(40);
    let long = "b".repeat(64);
    let samples: Vec<Vec<u8>> = vec![
        commit(None, "First commit\n"),
        commit(Some(&id), "\n\n  Fix the parser \r\n\nBody line one\nBody line two\n"),
        commit(Some(&id), ""),
        format!("tree {TREE}\nparent {id}\nparent {}\nauthor {WHO}\ncommitter Bot <bot@x> 5 -0000\nencoding latin-1\nmergetag object {id}\n type commit\n tag v1\n\nMerge\n", "c".repeat(40)).into_bytes(),
        format!("tree {long}\nauthor  <> 0 +0000\ncommitter {WHO}\n\nsha256 repo\n").into_bytes(),
        format!("object {id}\ntype commit\ntag v2.0\ntagger {WHO}\n\nRelease\n").into_bytes(),
        [commit(Some(&id), "Not UTF-8: "), vec![0xff, 0xfe, b'\n']].concat(),
        commit(Some(&id), "Emoji \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} and a\u{200D}b\u{202E}c\u{7}\n"),
    ];
    let read = samples.iter().map(|raw| {
        let object = parse(raw).unwrap();
        let armored = "-----BEGIN SSH SIGNATURE-----\nAAAA\nBBBB\n-----END SSH SIGNATURE-----\n";
        json!({
            "raw": b64(raw),
            "kind": object.kind.name(),
            "target": object.target,
            "parents": object.parents,
            "author": [object.author.name, object.author.email, object.author.time, object.author.zone],
            "committer": [object.committer.name, object.committer.email, object.committer.time, object.committer.zone],
            "tag": object.tag,
            "extra": object.extra,
            "message": object.message,
            "subject": object.subject(),
            "content_key": hex(&object.content_key()),
            "armored": armored,
            "signed_id": object.signed_id(armored),
        })
    });
    Value::Array(read.collect())
}

fn refused() -> Value {
    let id = "a".repeat(40);
    let samples = [
        "hello".to_string(),
        format!("tree {TREE}\nauthor {WHO}\ncommitter {WHO}\n"),
        format!("tree {TREE}\nauthor {WHO}\n\nno committer\n"),
        format!("tree {TREE}\nauthor {WHO}\ncommitter {WHO}\nparent {id}\n\nlate parent\n"),
        format!("tree {TREE}\nauthor {WHO}\ncommitter {WHO}\ngpgsig x\n\nsigned already\n"),
        format!("tree {TREE}\nauthor {WHO}\ncommitter {WHO}\n\na zero \0 byte\n"),
        format!("tree {TREE}\nauthor Ada ada@example.com 1 +0000\ncommitter {WHO}\n\nno brackets\n"),
        format!("tree {TREE}\nauthor Ada <a> soon +0000\ncommitter {WHO}\n\nno time\n"),
        format!("tree {TREE}\nauthor Ada <a> 1 +00000\ncommitter {WHO}\n\nlong zone\n"),
        format!("tree {TREE}\nparent {}\nauthor {WHO}\ncommitter {WHO}\n\nmixed sizes\n", "b".repeat(64)),
        format!("tree {}\nauthor {WHO}\ncommitter {WHO}\n\nupper case\n", TREE.to_uppercase()),
        format!(" tree {TREE}\nauthor {WHO}\ncommitter {WHO}\n\nstarts with a space\n"),
        format!("object {id}\ntype commit\ntag v1\ntagger {WHO}\nnew x\n\nunknown header\n"),
    ];
    samples
        .iter()
        .inspect(|raw| assert!(parse(raw.as_bytes()).is_err(), "{raw}"))
        .map(|raw| b64(raw.as_bytes()))
        .collect()
}

fn shown() -> Value {
    let samples = [
        "plain text\twith a tab\nand a line",
        "windows\r\nline and a lone\rreturn",
        "rtl \u{202E}gnp.exe and \u{2066}isolate\u{2069}",
        "zero\u{200B}width \u{FEFF}mark \u{00AD}hyphen \u{3164}filler",
        "family \u{1F468}\u{200D}\u{1F469} but a\u{200D}b and \u{200D}start",
        "tag \u{E0041}\u{E007F} bell\u{7} del\u{7f} nel\u{85}",
        "variation \u{2764}\u{FE0F} stays",
    ];
    samples.iter().map(|text| json!({ "in": text, "out": visible(text) })).collect()
}

fn sshsig() -> Value {
    let point = key(7).public();
    let public = PublicKey::p256(&point).unwrap();
    let raws = [[0x11u8; 64], [0x91; 64], {
        let mut short = [0x33; 64];
        short[..3].fill(0);
        short[32] = 0;
        short[33] = 0x80;
        short
    }];
    json!({
        "public": b64(&point),
        "line": public.line(),
        "fingerprint": public.fingerprint(),
        "message": b64(b"a message"),
        "to_sign": b64(&to_sign(b"a message")),
        "signatures": raws.iter().map(|raw| json!({
            "raw": b64(raw),
            "armored": armor(&envelope(&public, raw).unwrap()),
        })).collect::<Vec<_>>(),
    })
}

fn push() -> Push {
    Push { endpoint: "https://push.example.com/wpush/v2/abc?x=1".into(), key: key(9).public(), auth: [5; 16] }
}

fn request() -> Request {
    Request {
        id: [1; 16],
        at: 1_766_480_000,
        ttl: 120,
        pc: "Desk PC".into(),
        facts: Facts {
            program: Some("claude.exe".into()),
            repo: Some("nod".into()),
            branch: Some("main".into()),
            files: vec!["src/a.rs".into(), "naïve \"quoted\".txt".into()],
            lines: vec![(12, 0), (108, 7)],
            changed: Some((4, 120, 7)),
            parent_unsigned: true,
            secret: Some(Flagged { file: "config/.env".into(), count: 2 }),
            workflow: Some(Flagged { file: ".github/workflows/release.yml".into(), count: 1 }),
        },
        reply: [2; 32],
        moz: Some(push()),
        relays: vec!["nos.lol".into(), "ws://127.0.0.1:7000".into()],
        offer: Some(Offer { kind: BatchKind::Rebase, step: 2, total: 9 }),
        test: true,
        big: false,
    }
}

fn plain_request() -> Request {
    Request { facts: Facts::default(), moz: None, offer: None, test: false, relays: vec![], big: true, ..request() }
}

fn to_phone() -> Vec<(ToPhone, &'static [u8])> {
    vec![
        (ToPhone::Linked { pc: "Desk PC".into(), relays: vec!["wss://nos.lol".into()] }, b""),
        (ToPhone::Request(Box::new(request())), b"the commit"),
        (ToPhone::Request(Box::new(plain_request())), b""),
        (ToPhone::Object { id: [1; 16], files: vec![], lines: vec![] }, b"a long commit"),
        (ToPhone::Object { id: [1; 16], files: request().facts.files, lines: request().facts.lines }, b"a commit"),
        (ToPhone::Done { id: [1; 16], how: How::Received }, b""),
        (ToPhone::Done { id: [1; 16], how: How::Elsewhere }, b""),
        (ToPhone::Done { id: [1; 16], how: How::Denied }, b""),
        (ToPhone::Done { id: [1; 16], how: How::Gone }, b""),
        (ToPhone::Unlinked, b""),
    ]
}

fn to_pc() -> Vec<(ToPc, &'static [u8])> {
    vec![
        (ToPc::Seen { id: [1; 16], listen: [3; 32], want: false }, b""),
        (ToPc::Seen { id: [1; 16], listen: [3; 32], want: true }, b""),
        (ToPc::Answer { id: [1; 16], yes: true, key: WhichKey::Sign, batch: true, why: None }, &[4; 64]),
        (ToPc::Answer { id: [1; 16], yes: true, key: WhichKey::Batch, batch: false, why: None }, &[4; 64]),
        (ToPc::Answer { id: [1; 16], yes: false, key: WhichKey::Sign, batch: false, why: None }, b""),
        (
            ToPc::Answer { id: [1; 16], yes: false, key: WhichKey::Sign, batch: false, why: Some("Split it".into()) },
            b"",
        ),
        (ToPc::Card { at: 1_766_480_000, push: push() }, b""),
        (ToPc::Unlinked { at: 1_766_480_000 }, b""),
    ]
}

fn frames() -> Value {
    json!({
        "to_phone": to_phone().iter().map(|(m, more)| b64(&messages::frame(m, more))).collect::<Vec<_>>(),
        "to_pc": to_pc().iter().map(|(m, more)| b64(&messages::frame(m, more))).collect::<Vec<_>>(),
    })
}

fn invite() -> (Invite, Hello) {
    let invite = Invite {
        key: key(3).public(),
        secret: [8; 32],
        sender: key(4).public(),
        relays: vec!["wss://nos.lol".into(), "ws://127.0.0.1:7000/a".into()],
        pc: "Ada's désk & more".into(),
    };
    let hello = Hello {
        name: "Phone".into(),
        key: b64(&key(5).public()),
        sign: b64(&key(6).public()),
        batch: b64(&key(7).public()),
        push: push(),
        mailbox: "ab".repeat(32),
    };
    (invite, hello)
}

fn link() -> Value {
    let (invite, hello) = invite();
    json!({
        "text": invite.text(),
        "key": b64(&invite.key),
        "secret": b64(&invite.secret),
        "sender": b64(&invite.sender),
        "relays": invite.relays,
        "pc": invite.pc,
        "meeting": hex(&invite.meeting()),
        "hello": hello,
        "code": invite.code(&hello),
    })
}

fn relays() -> Value {
    let event = nostr::Event {
        id: "00".repeat(32),
        pubkey: "11".repeat(32),
        created_at: 1_766_480_000,
        kind: nostr::PASSING,
        tags: vec![vec!["p".into(), "22".repeat(32)]],
        content: "aGk=".into(),
        sig: "33".repeat(64),
    };
    let addresses = [
        "wss://nos.lol",
        "nos.lol/",
        " wss://relay.example.com:443/a ",
        "ws://127.0.0.1:9",
        "ws://nos.lol",
        "http://nos.lol",
        "localhost",
        "",
        "wss://",
        "nos.lol?x=1",
        "wss://a.b/~x%20",
    ];
    json!({
        "publish": nostr::publish(&event),
        "listen": nostr::listen("in", &[[0x22; 32]]),
        "addresses": addresses.iter().map(|text| json!({ "in": text, "out": nostr::relay_address(text).ok() })).collect::<Vec<_>>(),
    })
}

fn chains() -> Value {
    let id = |c: char| c.to_string().repeat(40);
    let run = Offer::run();
    let rebase = |step, total| Offer { kind: BatchKind::Rebase, step, total };
    type Step = (char, char, u64);
    let cases: Vec<(Offer, Vec<Step>)> = vec![
        (run, vec![('b', 'c', 10), ('c', 'd', 39), ('0', 'e', 40), ('d', 'e', 70)]),
        (run, vec![('b', 'c', 29), ('c', 'd', 58), ('d', 'e', 88)]),
        (rebase(1, 3), vec![('b', 'c', 400), ('c', 'd', 800), ('a', 'e', 850), ('e', 'f', 899), ('f', '1', 899)]),
        (rebase(1, 2), vec![('b', 'c', 10), ('b', 'd', 20), ('d', 'e', 900)]),
        (rebase(3, 2), vec![]),
        (rebase(1, 500), vec![('b', 'c', 1)]),
        (Offer { kind: BatchKind::Run, step: 1, total: 25 }, vec![]),
        (Offer { kind: BatchKind::Run, step: 0, total: 900 }, vec![('b', 'c', 1)]),
    ];
    let start = 1000;
    let play = |(offer, steps): (Offer, Vec<Step>)| {
        let first = parse(&commit(Some(&id('a')), "one\n")).unwrap();
        let mut batch = Batch::open(offer, &first, id('b'), start);
        let opened = batch.left;
        let steps: Vec<Value> = steps
            .into_iter()
            .map(|(parent, becomes, after)| {
                let next = parse(&commit(Some(&id(parent)), "next\n")).unwrap();
                let allowed = batch.allows(&next, start + after);
                if allowed {
                    batch.signed(&next, id(becomes), start + after);
                }
                json!({ "parent": id(parent), "id": id(becomes), "at": start + after, "allowed": allowed, "left": batch.left })
            })
            .collect();
        json!({ "offer": offer, "makes_sense": offer.makes_sense(), "opened": opened, "start": start, "steps": steps })
    };
    cases.into_iter().map(play).collect()
}

// Sealed with fresh random keys, so these are opened and not compared.
fn sealed() -> Value {
    let (pc, phone) = (key(3), key(5));
    let (invite, hello) = invite();
    let request =
        messages::seal_to_phone(&pc, &phone.public(), &ToPhone::Request(Box::new(request())), b"the commit").unwrap();
    let pushed = webpush::encrypt(&key(9).public(), &[5; 16], b"a push").unwrap();
    json!({
        "pc": [b64(&pc.to_bytes()), b64(&pc.public())],
        "phone": [b64(&phone.to_bytes()), b64(&phone.public())],
        "browser": [b64(&key(9).to_bytes()), b64(&key(9).public())],
        "auth": b64(&[5; 16]),
        "request": b64(&request),
        "answer": b64(&messages::seal_to_pc(&phone, &pc.public(), &to_pc()[2].0, &[4; 64]).unwrap()),
        "hello": b64(&invite.answer(&hello).unwrap()),
        "push": b64(&pushed),
    })
}

fn fixed() -> Map<String, Value> {
    let parts = [
        ("objects", objects()),
        ("refused", refused()),
        ("visible", shown()),
        ("sshsig", sshsig()),
        ("frames", frames()),
        ("link", link()),
        ("relays", relays()),
        ("chains", chains()),
    ];
    parts.into_iter().map(|(name, value)| (name.to_string(), value)).collect()
}

fn check_sealed(all: &Value) {
    let bytes = |name: &str| unb64(all[name].as_str().unwrap()).unwrap();
    let (pc, phone) = (key(3), key(5));
    let (request_back, commit) = messages::open_from_pc(&phone, &pc.public(), &bytes("request")).unwrap();
    assert_eq!((request_back, commit.as_slice()), (ToPhone::Request(Box::new(request())), b"the commit".as_slice()));
    let (answer, signature) = messages::open_from_phone(&pc, &phone.public(), &bytes("answer")).unwrap();
    assert_eq!((answer, signature), (to_pc()[2].0.clone(), vec![4; 64]));
    let (invite, hello) = invite();
    assert_eq!(invite.open(&key(3), &bytes("hello")).unwrap(), hello);
    assert_eq!(webpush::decrypt(&key(9), &[5; 16], &bytes("push")).unwrap(), b"a push");
}

#[test]
fn the_shared_bytes_still_match() {
    let mut all: Value = serde_json::from_slice(&std::fs::read(file()).unwrap()).unwrap();
    if std::env::var_os("NOD_WRITE_VECTORS").is_some() {
        all.as_object_mut().unwrap().extend(fixed());
        all["sealed"] = sealed();
        std::fs::write(file(), serde_json::to_string_pretty(&all).unwrap() + "\n").unwrap();
    }
    for (name, value) in fixed() {
        assert_eq!(all[&name], value, "{name}");
    }
    check_sealed(&all["sealed"]);
}

// What the phone's own code made, when its tests have just been run with NOD_PHONE_BYTES set.
#[test]
fn what_the_phone_made_opens_here() {
    let Some(path) = std::env::var_os("NOD_PHONE_BYTES") else { return };
    let all: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    check_sealed(&all);
    let events: Vec<nostr::Event> = serde_json::from_value(all["events"].clone()).unwrap();
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(nostr::Event::is_genuine));
    assert_eq!(events[0].address(), Some([0x22; 32]));
    assert_eq!(events[0].body().unwrap(), b"hi");
    let object = parse(&commit(None, "First commit\n")).unwrap();
    let signature = unb64(all["signature"].as_str().unwrap()).unwrap();
    let public = PublicKey::p256(&unb64(all["signer"].as_str().unwrap()).unwrap()).unwrap();
    let whole = envelope(&public, &signature).unwrap();
    nod_protocol::sshsig::verify(&public, &whole, object.raw()).unwrap();
    assert_eq!(armor(&whole), all["armored"].as_str().unwrap());
}
