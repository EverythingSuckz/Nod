// Stand-ins for the outside world: relays, push services, a phone, git's settings, a repo.
use crate::context;
use crate::install::{RunOutput, Runner};
use crate::prompt::{LocalPrompter, OpenPrompt, PromptAnswer, PromptRequest, Status};
use crate::store::SecretStore;
use anyhow::Result;
use nod_protocol::chain::{Batch, Offer};
use nod_protocol::hpke::KeyPair;
use nod_protocol::link::{Hello, Invite};
use nod_protocol::messages::{self, Facts, How, Push, Request, ToPc, ToPhone, WhichKey};
use nod_protocol::nostr::{self, Address, Event, Heard};
use nod_protocol::object::{parse, Object};
use nod_protocol::passkey::APPLICATION;
use nod_protocol::sshsig::{armor, envelope, to_sign, wrapped, PublicKey};
use nod_protocol::{b64, hex, random, webpush};
use p256::ecdsa::signature::Signer;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

const TURN: Duration = Duration::from_millis(15);

pub struct SoftKey(p256::ecdsa::SigningKey);

impl Default for SoftKey {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftKey {
    pub fn new() -> Self {
        Self(p256::ecdsa::SigningKey::from_slice(&KeyPair::generate().to_bytes()).unwrap())
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(p256::ecdsa::SigningKey::from_slice(bytes).unwrap())
    }

    pub fn point(&self) -> Vec<u8> {
        self.0.verifying_key().to_encoded_point(false).as_bytes().to_vec()
    }

    pub fn public(&self) -> PublicKey {
        PublicKey::p256(&self.point()).unwrap()
    }

    pub fn sign_data(&self, data: &[u8]) -> Vec<u8> {
        let signature: p256::ecdsa::Signature = self.0.sign(data);
        signature.to_bytes().to_vec()
    }

    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.sign_data(&to_sign(message))
    }

    pub fn passkey(&self) -> PublicKey {
        PublicKey::passkey(&self.point(), APPLICATION).unwrap()
    }

    pub fn sign_as_passkey(&self, message: &[u8]) -> Vec<u8> {
        let note = [5, 0, 0, 0, 1];
        [self.sign_data(&wrapped(APPLICATION, &note, &to_sign(message))), note.to_vec()].concat()
    }
}

pub fn hello(name: &str) -> Hello {
    Hello {
        name: name.into(),
        key: b64(&KeyPair::generate().public()),
        sign: b64(&SoftKey::new().point()),
        batch: b64(&SoftKey::new().point()),
        push: Push { endpoint: "https://push.example.com/x".into(), key: KeyPair::generate().public(), auth: random() },
        mailbox: hex(&nostr::new_key().verifying_key().to_bytes()),
    }
}

pub fn commit_on(parent: &str) -> Object {
    let who = "Alex <alex@example.com> 1766480000 +0000";
    let text = format!(
        "tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nparent {parent}\nauthor {who}\ncommitter {who}\n\nWork on {parent}\n"
    );
    parse(text.as_bytes()).unwrap()
}

pub struct Repo {
    pub dir: tempfile::TempDir,
}

impl Default for Repo {
    fn default() -> Self {
        Self::new()
    }
}

impl Repo {
    pub fn new() -> Self {
        let repo = Self { dir: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(repo.path()).unwrap();
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    pub fn command(&self) -> std::process::Command {
        let mut command = crate::quiet("git");
        command
            .current_dir(self.path())
            .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Alex")
            .env("GIT_AUTHOR_EMAIL", "alex@example.com")
            .env("GIT_COMMITTER_NAME", "Alex")
            .env("GIT_COMMITTER_EMAIL", "alex@example.com");
        command
    }

    pub fn git(&self, args: &[&str]) -> String {
        let output = self.command().args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    pub fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path().join(name), text).unwrap();
        self.git(&["add", name]);
    }

    pub fn commit(&self, message: &str) {
        self.git(&["commit", "-q", "-m", message]);
    }

    pub fn commit_object(&self, message: &str) -> Object {
        let tree = self.git(&["write-tree"]);
        let parent = self.command().args(["rev-parse", "-q", "--verify", "HEAD"]).output().unwrap();
        let parent = String::from_utf8_lossy(&parent.stdout).trim().to_string();
        let parent = if parent.is_empty() { parent } else { format!("parent {parent}\n") };
        let who = "Alex <alex@example.com> 1766480000 +0000";
        parse(format!("tree {tree}\n{parent}author {who}\ncommitter {who}\n\n{message}\n").as_bytes()).unwrap()
    }

    pub fn facts(&self, object: &Object) -> Facts {
        context::facts(&self.path(), context::find_repo(&self.path()).as_ref(), object, &[])
    }
}

#[derive(Default)]
pub struct FakeGit {
    values: Mutex<BTreeMap<String, String>>,
}

impl FakeGit {
    pub fn with(values: &[(&str, &str)]) -> Self {
        let git = Self::default();
        values.iter().for_each(|(name, value)| git.set(name, value));
        git
    }

    pub fn set(&self, name: &str, value: &str) {
        self.values.lock().unwrap().insert(name.into(), value.into());
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.values.lock().unwrap().get(name).cloned()
    }

    pub fn all(&self) -> BTreeMap<String, String> {
        self.values.lock().unwrap().clone()
    }
}

impl Runner for FakeGit {
    fn run(&self, program: &str, args: &[&str]) -> Result<RunOutput> {
        let said = |status: i32, text: String| Ok(RunOutput { status, stdout: text });
        match (program, args) {
            ("git", ["config", "--global", "-z", "--get-regexp", "."]) => {
                let all = self.all();
                let text = all.iter().map(|(name, value)| format!("{}\n{value}\0", name.to_lowercase())).collect();
                said(if all.is_empty() { 1 } else { 0 }, text)
            }
            ("git", ["config", "--global", "--unset", name]) => {
                let gone = self.values.lock().unwrap().remove(*name).is_some();
                said(if gone { 0 } else { 5 }, String::new())
            }
            ("git", ["config", "--global", name, value]) => {
                self.set(name, value);
                said(0, String::new())
            }
            _ => panic!("unexpected: {program} {args:?}"),
        }
    }
}

fn serve(stream: TcpStream, out: &Receiver<String>, over: &dyn Fn() -> bool, heard: &mut dyn FnMut(&str)) {
    let Ok(mut socket): Result<WebSocket<TcpStream>, _> = tungstenite::accept(stream) else { return };
    let _ = socket.get_ref().set_read_timeout(Some(TURN));
    while !over() {
        for text in out.try_iter() {
            if socket.send(Message::text(text)).is_err() {
                return;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => heard(text.as_str()),
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

struct Client {
    number: usize,
    filters: Vec<(String, Value)>,
    out: Sender<String>,
}

#[derive(Default)]
struct RelayState {
    clients: Vec<Client>,
    kept: Vec<Event>,
    round: usize,
    deaf: Option<usize>,
    next: usize,
    slow: Duration,
    took: usize,
}

#[derive(Clone)]
pub struct FakeRelay {
    port: u16,
    state: Arc<Mutex<RelayState>>,
}

fn fits(filter: &Value, event: &Event) -> bool {
    let has = |name: &str, value: Value| filter[name].as_array().is_none_or(|all| all.contains(&value));
    let tag = |name: &str| event.tags.iter().find(|tag| tag[0] == name).map(|tag| json!(tag[1])).unwrap_or(Value::Null);
    has("kinds", json!(event.kind)) && has("authors", json!(event.pubkey)) && has("#p", tag("p")) && has("#d", tag("d"))
}

impl FakeRelay {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = Self { port: listener.local_addr().unwrap().port(), state: Arc::default() };
        let me = relay.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let me = me.clone();
                std::thread::spawn(move || me.client(stream));
            }
        });
        relay
    }

    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    pub fn listeners(&self) -> usize {
        self.state.lock().unwrap().clients.iter().filter(|client| !client.filters.is_empty()).count()
    }

    pub fn hang_up(&self) {
        let mut state = self.state.lock().unwrap();
        state.round += 1;
        state.clients.clear();
    }

    pub fn slow_down(&self, by: Duration) {
        self.state.lock().unwrap().slow = by;
    }

    pub fn took(&self) -> usize {
        self.state.lock().unwrap().took
    }

    // The connections stay open, but nothing said on them is read or answered any more.
    pub fn go_deaf(&self) {
        {
            let mut state = self.state.lock().unwrap();
            state.deaf = Some(state.round);
        }
        self.hang_up();
    }

    fn client(&self, stream: TcpStream) {
        let (out, inbox) = channel();
        let (round, number) = {
            let mut state = self.state.lock().unwrap();
            state.next += 1;
            let number = state.next;
            state.clients.push(Client { number, filters: Vec::new(), out: out.clone() });
            (state.round, number)
        };
        let over = || {
            let over = self.state.lock().unwrap().round != round;
            if over && self.state.lock().unwrap().deaf == Some(round) {
                std::thread::sleep(Duration::from_secs(60));
            }
            over
        };
        serve(stream, &inbox, &over, &mut |text| {
            let value: Value = serde_json::from_str(text).unwrap();
            if value[0] == "EVENT" {
                let slow = self.state.lock().unwrap().slow;
                std::thread::sleep(slow);
            }
            let mut state = self.state.lock().unwrap();
            if value[0] == "REQ" {
                let (name, filter) = (value[1].as_str().unwrap().to_string(), value[2].clone());
                for event in state.kept.iter().filter(|event| fits(&filter, event)) {
                    let _ = out.send(json!(["EVENT", name, event]).to_string());
                }
                let _ = out.send(json!(["EOSE", name]).to_string());
                state
                    .clients
                    .iter_mut()
                    .filter(|c| c.number == number)
                    .for_each(|c| c.filters.push((name.clone(), filter.clone())));
            } else if value[0] == "EVENT" {
                let event: Event = serde_json::from_value(value[1].clone()).unwrap();
                state.took += 1;
                let _ = out.send(json!(["OK", event.id, true, ""]).to_string());
                for client in &state.clients {
                    if let Some((name, _)) = client.filters.iter().find(|(_, filter)| fits(filter, &event)) {
                        let _ = client.out.send(json!(["EVENT", name, event]).to_string());
                    }
                }
                if event.kind == nostr::KEPT {
                    state.kept.push(event);
                }
            }
        });
        self.state.lock().unwrap().clients.retain(|client| client.number != number);
    }
}

type Asked = (String, String, HashMap<String, String>, Vec<u8>);

fn read_request(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let (method, path) = (line.split(' ').next()?.to_string(), line.split(' ').nth(1)?.to_string());
    let mut headers = HashMap::new();
    loop {
        line.clear();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim().split_once(':') else { break };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
    }
    let length = headers.get("content-length").map_or(Some(0), |length| length.parse().ok())?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some((method, path, headers, body))
}

pub struct Pushed {
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub struct FakePush {
    port: u16,
    codes: Arc<Mutex<VecDeque<u16>>>,
    inbox: Arc<Mutex<VecDeque<Pushed>>>,
}

impl FakePush {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service =
            Self { port: listener.local_addr().unwrap().port(), codes: Arc::default(), inbox: Arc::default() };
        let me = service.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let me = me.clone();
                std::thread::spawn(move || me.request(stream));
            }
        });
        service
    }

    fn request(&self, mut stream: TcpStream) -> Option<()> {
        let (_, path, headers, body) = read_request(&stream)?;
        let code = self.codes.lock().unwrap().pop_front().unwrap_or(201);
        if code < 300 {
            self.inbox.lock().unwrap().push_back(Pushed { path, headers, body });
        }
        write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()
    }

    pub fn subscribe(&self) -> (KeyPair, Push) {
        let key = KeyPair::generate();
        let endpoint = format!("http://127.0.0.1:{}/send/{}", self.port, hex(&random::<8>()));
        let push = Push { endpoint, key: key.public(), auth: random() };
        (key, push)
    }

    pub fn answer_with(&self, codes: &[u16]) {
        self.codes.lock().unwrap().extend(codes);
    }

    pub fn next(&self) -> Option<Pushed> {
        self.inbox.lock().unwrap().pop_front()
    }

    fn next_for(&self, push: &Push) -> Option<Pushed> {
        self.take(push, |_| true)
    }

    fn take(&self, push: &Push, wanted: impl Fn(&Pushed) -> bool) -> Option<Pushed> {
        let mut inbox = self.inbox.lock().unwrap();
        let at = inbox.iter().position(|pushed| push.endpoint.ends_with(&pushed.path) && wanted(pushed))?;
        inbox.remove(at)
    }
}

#[derive(Default)]
struct Account {
    says: VecDeque<String>,
    keys: Vec<(usize, String)>,
    given: usize,
    added: Vec<(String, String)>,
    refused: Option<(String, String)>,
}

impl Account {
    fn take(&mut self, key: String) {
        self.given += 1;
        self.keys.push((self.given, key));
    }
}

#[derive(Clone)]
pub struct FakeGitHub {
    port: u16,
    account: Arc<Mutex<Account>>,
}

impl FakeGitHub {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = Self { port: listener.local_addr().unwrap().port(), account: Arc::default() };
        let me = fake.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let Some((method, path, headers, body)) = read_request(&stream) else { continue };
                let (code, answer) = me.answer(&method, &path, &headers, &body);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        fake
    }

    pub fn client(&self) -> crate::net::github::GitHub {
        let at = format!("http://127.0.0.1:{}", self.port);
        crate::net::github::GitHub::at(&at, &at, "Iv1.pretend")
    }

    pub fn say(&self, errors: &[&str]) {
        self.account.lock().unwrap().says.extend(errors.iter().map(|error| error.to_string()));
    }

    pub fn has(&self, line: &str) {
        self.account.lock().unwrap().take(line.into());
    }

    pub fn keys(&self) -> Vec<String> {
        self.account.lock().unwrap().keys.iter().map(|(_, key)| key.clone()).collect()
    }

    pub fn refuse(&self, blob: &str, why: &str) {
        self.account.lock().unwrap().refused = Some((blob.into(), why.into()));
    }

    pub fn added(&self) -> Vec<(String, String)> {
        self.account.lock().unwrap().added.clone()
    }

    fn answer(&self, method: &str, path: &str, headers: &HashMap<String, String>, body: &[u8]) -> (u16, String) {
        use serde_json::{json, Value};
        let mut account = self.account.lock().unwrap();
        let body = String::from_utf8_lossy(body);
        if path.starts_with("/login/") && !body.contains("client_id=Iv1.pretend") {
            return (404, json!({ "error": "Not Found" }).to_string());
        }
        if path == "/login/device/code" {
            let answer = json!({ "device_code": "device", "user_code": "WDJB-MJHT", "expires_in": 900, "interval": 0 });
            return (200, answer.to_string());
        }
        if path == "/login/oauth/access_token" {
            assert!(body.contains("device_code=device") && body.contains("grant_type=urn%3Aietf"), "{body}");
            let answer = match account.says.pop_front() {
                Some(error) if error == "slow_down" => json!({ "error": error, "interval": 1 }),
                Some(error) => json!({ "error": error }),
                None => json!({ "access_token": "ghu_pretend", "token_type": "bearer", "scope": "" }),
            };
            return (200, answer.to_string());
        }
        if headers.get("authorization").map(String::as_str) != Some("Bearer ghu_pretend") {
            return (401, json!({ "message": "Requires authentication" }).to_string());
        }
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if let Some(id) = path.strip_prefix("/user/ssh_signing_keys/") {
            assert_eq!(method, "DELETE");
            let had = account.keys.len();
            account.keys.retain(|(number, _)| number.to_string() != id);
            return if account.keys.len() < had {
                (204, String::new())
            } else {
                (404, json!({ "message": "Not Found" }).to_string())
            };
        }
        assert_eq!(path, "/user/ssh_signing_keys");
        if method == "GET" {
            let page: usize = query.rsplit('=').next().unwrap().parse().unwrap();
            let keys: Vec<_> = account
                .keys
                .iter()
                .skip((page - 1) * 100)
                .take(100)
                .map(|(id, key)| json!({ "id": id, "key": key }))
                .collect();
            return (200, Value::from(keys).to_string());
        }
        let asked: Value = serde_json::from_str(&body).unwrap();
        let (title, key) = (asked["title"].as_str().unwrap().to_string(), asked["key"].as_str().unwrap().to_string());
        if let Some((_, why)) = account.refused.as_ref().filter(|(blob, _)| key.contains(blob.as_str())) {
            let answer = json!({ "message": "Validation Failed", "errors": [{ "field": "key", "message": why }] });
            return (422, answer.to_string());
        }
        account.take(key.clone());
        account.added.push((title, key.clone()));
        (201, json!({ "id": 1, "key": key }).to_string())
    }
}

#[derive(Clone, Default)]
struct Published {
    answer: Option<String>,
    file: Vec<u8>,
}

#[derive(Clone)]
pub struct FakeReleases {
    port: u16,
    published: Arc<Mutex<Published>>,
}

impl FakeReleases {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = Self { port: listener.local_addr().unwrap().port(), published: Arc::default() };
        let published = fake.published.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let Some((_, path, _, _)) = read_request(&stream) else { continue };
                let Published { answer, file } = published.lock().unwrap().clone();
                let (head, body) = match (path.as_str(), answer) {
                    ("/releases/latest", Some(answer)) => ("200 X".to_string(), answer.into_bytes()),
                    ("/file", _) => ("200 X".into(), file),
                    (path, Some(_)) if path.starts_with("/releases/download/v") => {
                        ("302 X\r\nLocation: /file".into(), Vec::new())
                    }
                    _ => ("404 X".into(), Vec::new()),
                };
                let length = body.len();
                let _ = write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&body);
            }
        });
        fake
    }

    pub fn publish(&self, version: &str, file: &[u8]) {
        use sha2::{Digest, Sha256};
        let digest = format!("sha256:{}", hex(&Sha256::digest(file)));
        let setup = json!({ "name": crate::net::releases::SETUP, "size": file.len(), "digest": digest });
        let answer = json!({ "tag_name": format!("v{version}"), "assets": [setup] }).to_string();
        *self.published.lock().unwrap() = Published { answer: Some(answer), file: file.into() };
    }

    pub fn serve(&self, file: &[u8]) {
        self.published.lock().unwrap().file = file.into();
    }

    pub fn client(&self) -> crate::net::releases::Releases {
        let at = format!("http://127.0.0.1:{}", self.port);
        crate::net::releases::Releases::at(&at, &at)
    }
}

type Lines = Arc<Mutex<Vec<(String, String, Sender<String>)>>>;

#[derive(Clone)]
pub struct FakeMozilla {
    port: u16,
    post: FakePush,
    lines: Lines,
}

impl FakeMozilla {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let service = Self { port, post: FakePush::start(), lines: Arc::default() };
        let (lines, post) = (service.lines.clone(), service.post.port);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let lines = lines.clone();
                std::thread::spawn(move || Self::client(stream, &lines, post));
            }
        });
        let me = service.clone();
        std::thread::spawn(move || loop {
            match me.post.next() {
                Some(pushed) => me.forward(&pushed.path, &pushed.body),
                None => std::thread::sleep(TURN),
            }
        });
        service
    }

    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}/", self.port)
    }

    fn client(stream: TcpStream, lines: &Lines, post: u16) {
        let (out, inbox) = channel();
        let mut me = String::new();
        serve(stream, &inbox, &|| false, &mut |text| {
            let said: Value = serde_json::from_str(text).unwrap();
            match said["messageType"].as_str() {
                Some("hello") => {
                    let known = said["uaid"].as_str().unwrap_or("").to_string();
                    let mut lines = lines.lock().unwrap();
                    me = if lines.iter().any(|line| line.0 == known) { known } else { hex(&random::<16>()) };
                    lines.iter_mut().filter(|line| line.0 == me).for_each(|line| line.2 = out.clone());
                    let _ = out.send(json!({ "messageType": "hello", "uaid": me, "status": 200 }).to_string());
                }
                Some("register") => {
                    let channel = said["channelID"].as_str().unwrap();
                    lines.lock().unwrap().push((me.clone(), channel.into(), out.clone()));
                    let endpoint = format!("http://127.0.0.1:{post}/{channel}");
                    let reply = json!({ "messageType": "register", "channelID": channel, "status": 200, "pushEndpoint": endpoint });
                    let _ = out.send(reply.to_string());
                }
                _ => {}
            }
        });
    }

    pub fn deliver(&self, push: &Push, plain: &[u8]) {
        self.forward(&push.endpoint, &webpush::encrypt(&push.key, &push.auth, plain).unwrap());
    }

    fn forward(&self, address: &str, body: &[u8]) {
        let lines = self.lines.lock().unwrap();
        let line = lines.iter().find(|line| address.ends_with(&line.1)).expect("a channel that exists");
        let note = json!({ "messageType": "notification", "channelID": line.1, "version": "1", "data": b64(body) });
        let _ = line.2.send(note.to_string());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    Approve,
    ApproveBatch,
    Deny,
    Leave,
    SignOther,
    OtherKey,
}

pub struct PhoneKeys {
    link: KeyPair,
    sign: SoftKey,
    batch: SoftKey,
    mailbox: k256::schnorr::SigningKey,
}

pub struct FakePhone {
    keys: PhoneKeys,
    push_key: KeyPair,
    push: Push,
    service: FakePush,
    pub by_mozilla: Option<FakeMozilla>,
    pc: Option<[u8; 65]>,
    batch: Option<Batch>,
    pub seen: Vec<Request>,
    pub files: Vec<String>,
    pub done: Vec<How>,
    pub linked: Option<String>,
    pub asked: usize,
    pub reason: Option<String>,
}

struct Talk {
    socket: WebSocket<TcpStream>,
}

impl Talk {
    fn open(relay: &str) -> Option<Self> {
        let stream = TcpStream::connect(relay.strip_prefix("ws://")?).ok()?;
        let (socket, _) = tungstenite::client(relay, stream).ok()?;
        socket.get_ref().set_read_timeout(Some(TURN)).ok()?;
        Some(Self { socket })
    }

    fn say(&mut self, text: String) {
        let _ = self.socket.send(Message::text(text));
    }

    fn hear(&mut self) -> Heard {
        match self.socket.read() {
            Ok(Message::Text(text)) => nostr::hear(text.as_str()),
            _ => Heard::Other,
        }
    }
}

impl FakePhone {
    pub fn new(service: &FakePush) -> Self {
        let (push_key, push) = service.subscribe();
        Self {
            keys: PhoneKeys {
                link: KeyPair::generate(),
                sign: SoftKey::new(),
                batch: SoftKey::new(),
                mailbox: nostr::new_key(),
            },
            push_key,
            push,
            service: service.clone(),
            by_mozilla: None,
            pc: None,
            batch: None,
            seen: Vec::new(),
            files: Vec::new(),
            done: Vec::new(),
            linked: None,
            asked: 0,
            reason: None,
        }
    }

    pub fn hello(&self, name: &str) -> Hello {
        Hello {
            name: name.into(),
            key: b64(&self.keys.link.public()),
            sign: b64(&self.keys.sign.point()),
            batch: b64(&self.keys.batch.point()),
            push: self.push.clone(),
            mailbox: hex(&self.keys.mailbox.verifying_key().to_bytes()),
        }
    }

    pub fn scan(&mut self, code: &str) -> String {
        let invite = Invite::parse(code).unwrap();
        let hello = self.hello("Pretend phone");
        let event = nostr::to_address(&invite.meeting(), &invite.answer(&hello).unwrap(), crate::now());
        for relay in &invite.relays {
            if let Some(mut talk) = Talk::open(relay) {
                talk.say(nostr::publish(&event));
                let started = Instant::now();
                while started.elapsed().as_secs() < 2 && !matches!(talk.hear(), Heard::Taken { .. }) {}
            }
        }
        self.pc = Some(invite.key);
        invite.code(&hello)
    }

    pub fn trust(&mut self, pc: [u8; 65]) {
        self.pc = Some(pc);
    }

    pub fn move_address(&mut self, relay: &str) {
        (self.push_key, self.push) = self.service.subscribe();
        let card = ToPc::Card { at: crate::now(), push: self.push.clone() };
        let sealed = messages::seal_to_pc(&self.keys.link, &self.pc.unwrap(), &card, b"").unwrap();
        let mut talk = Talk::open(relay).unwrap();
        talk.say(nostr::publish(&nostr::kept(&self.keys.mailbox, &sealed, crate::now())));
        let started = Instant::now();
        while started.elapsed().as_secs() < 2 && !matches!(talk.hear(), Heard::Taken { .. }) {}
    }

    fn open(&self, sealed: &[u8]) -> Option<(ToPhone, Vec<u8>)> {
        messages::open_from_pc(&self.keys.link, &self.pc?, sealed).ok()
    }

    pub fn answer(&mut self, tap: Tap, limit: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < limit {
            let Some(pushed) = self.service.next_for(&self.push) else {
                std::thread::sleep(TURN);
                continue;
            };
            let sealed = webpush::decrypt(&self.push_key, &self.push.auth, &pushed.body).unwrap();
            match self.open(&sealed) {
                Some((ToPhone::Linked { pc, .. }, _)) => self.linked = Some(pc),
                Some((ToPhone::Request(request), object)) => {
                    self.request(*request, object, tap, limit.saturating_sub(started.elapsed()));
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    // Which request the PC took back, once a push says so. Any other push is passed over.
    pub fn taken_back(&mut self, limit: Duration) -> Option<messages::Id> {
        let started = Instant::now();
        while started.elapsed() < limit {
            let Some(pushed) = self.service.next_for(&self.push) else {
                std::thread::sleep(TURN);
                continue;
            };
            let sealed = webpush::decrypt(&self.push_key, &self.push.auth, &pushed.body).unwrap();
            match self.open(&sealed) {
                Some((ToPhone::Done { id, how: How::Gone }, _)) => return Some(id),
                Some((ToPhone::Request(request), _)) => self.seen.push(*request),
                _ => {}
            }
        }
        None
    }

    fn say(&self, talk: &mut Talk, request: &Request, message: &ToPc, attached: &[u8]) {
        let sealed = messages::seal_to_pc(&self.keys.link, &self.pc.unwrap(), message, attached).unwrap();
        match (&self.by_mozilla, &request.moz, message) {
            (Some(service), Some(push), ToPc::Answer { .. }) => service.deliver(push, &sealed),
            _ => talk.say(nostr::publish(&nostr::to_address(&request.reply, &sealed, crate::now()))),
        }
    }

    fn request(&mut self, request: Request, mut object: Vec<u8>, tap: Tap, limit: Duration) {
        self.seen.push(request.clone());
        let started = Instant::now();
        let listen: Address = random();
        let relay = request.relays.iter().map(|r| nostr::relay_address(r).unwrap()).find_map(|r| Talk::open(&r));
        let mut talk = relay.expect("a relay");
        talk.say(nostr::listen("in", &[listen]));
        while started.elapsed() < limit && !matches!(talk.hear(), Heard::Ready) {}
        self.files = request.facts.files.clone();
        let cut = request.facts.changed.is_some_and(|(all, _, _)| self.files.len() < all as usize);
        let want = request.big || cut;
        self.say(&mut talk, &request, &ToPc::Seen { id: request.id, listen, want }, b"");
        while want && started.elapsed() < limit {
            let Heard::Event(event) = talk.hear() else { continue };
            if let Some((ToPhone::Object { id, files, .. }, attached)) = self.open(&event.body().unwrap()) {
                assert_eq!(id, request.id);
                (object, self.files) = (attached, files);
                break;
            }
        }
        let shown = parse(&object).unwrap();
        let now = crate::now();
        let in_batch =
            request.facts.secret.is_none() && self.batch.as_ref().is_some_and(|batch| batch.allows(&shown, now));
        let (which, yes) = if in_batch { (WhichKey::Batch, true) } else { (WhichKey::Sign, tap != Tap::Deny) };
        if !in_batch {
            self.asked += 1;
            if tap == Tap::Leave {
                return;
            }
        }
        let stranger = SoftKey::new();
        let key = match (tap, which) {
            (Tap::OtherKey, _) => &stranger,
            (_, WhichKey::Sign) => &self.keys.sign,
            (_, WhichKey::Batch) => &self.keys.batch,
        };
        let signature = match (yes, tap) {
            (false, _) => Vec::new(),
            (true, Tap::SignOther) => key.sign(b"another commit"),
            (true, _) => key.sign(&object),
        };
        let batch = !in_batch && tap == Tap::ApproveBatch;
        let why = self.reason.clone().filter(|_| !yes);
        let answer = ToPc::Answer { id: request.id, yes, key: which, batch, why };
        self.say(&mut talk, &request, &answer, &signature);
        if yes && (in_batch || batch) {
            let id = shown.signed_id(&armor(&envelope(&key.public(), &signature).unwrap()));
            match (&mut self.batch, in_batch) {
                (Some(open), true) => open.signed(&shown, id, now),
                _ => self.batch = Some(Batch::open(request.offer.unwrap_or(Offer::run()), &shown, id, now)),
            }
        }
        // It comes as a push when the PC missed where this phone listens.
        let done = |sealed: &[u8]| match self.open(sealed) {
            Some((ToPhone::Done { id, how }, _)) if id == request.id => Some(how),
            _ => None,
        };
        let pushed = |pushed: &Pushed| done(&webpush::decrypt(&self.push_key, &self.push.auth, &pushed.body).unwrap());
        while started.elapsed() < limit {
            let by_relay = match talk.hear() {
                Heard::Event(event) => done(&event.body().unwrap()),
                _ => None,
            };
            let by_push = || pushed(&self.service.take(&self.push, |one| pushed(one).is_some())?);
            if let Some(how) = by_relay.or_else(by_push) {
                self.done.push(how);
                return;
            }
        }
    }
}

pub struct FakePrompter {
    pub key: SoftKey,
    pub tap: Mutex<Tap>,
    pub after: Duration,
    pub reason: Mutex<Option<String>>,
    pub opened: Arc<Mutex<Vec<PromptRequest>>>,
    pub statuses: Arc<Mutex<Vec<Status>>>,
    pub closed: Arc<AtomicBool>,
}

impl FakePrompter {
    pub fn new(tap: Tap, after: Duration) -> Self {
        Self {
            key: SoftKey::new(),
            tap: Mutex::new(tap),
            after,
            reason: Mutex::default(),
            opened: Arc::default(),
            statuses: Arc::default(),
            closed: Arc::default(),
        }
    }
}

struct FakeOpen {
    statuses: Arc<Mutex<Vec<Status>>>,
    closed: Arc<AtomicBool>,
}

impl LocalPrompter for FakePrompter {
    fn open(
        &self,
        request: &PromptRequest,
        answer: Box<dyn FnOnce(PromptAnswer) + Send>,
    ) -> Result<Box<dyn OpenPrompt>> {
        self.opened.lock().unwrap().push(request.clone());
        let object = nod_protocol::unb64(&request.object)?;
        let (signature, tap, after) = (b64(&self.key.sign_as_passkey(&object)), *self.tap.lock().unwrap(), self.after);
        let reason = self.reason.lock().unwrap().clone();
        if tap != Tap::Leave {
            std::thread::spawn(move || {
                std::thread::sleep(after);
                answer(match tap {
                    Tap::Deny => PromptAnswer::Deny { reason },
                    _ => PromptAnswer::Signed { signature },
                });
            });
        }
        Ok(Box::new(FakeOpen { statuses: self.statuses.clone(), closed: self.closed.clone() }))
    }
}

impl OpenPrompt for FakeOpen {
    fn update(&mut self, status: &Status) {
        self.statuses.lock().unwrap().push(status.clone());
    }

    fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

pub fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(TURN);
    }
    done()
}

pub fn give(store: &dyn SecretStore, target: &str, secret: &[u8]) {
    store.set(target, secret).unwrap();
}
