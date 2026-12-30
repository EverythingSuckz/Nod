// The owner signs in with a short code, so Nod needs no secret and no server, and keeps nothing of it.
use anyhow::{bail, ensure, Context, Result};
use nod_protocol::sshsig::PublicKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

// Names Nod to GitHub. It is public: whoever has it can only ask an owner to sign in.
const CLIENT_ID: &str = "Iv23lidWUMxYB8x7zEeb";

pub const PAGE: &str = "https://github.com/login/device";
const GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const TURN: Duration = Duration::from_millis(100);
const PER_PAGE: usize = 100;

pub struct GitHub {
    agent: ureq::Agent,
    site: String,
    api: String,
    client: String,
}

pub struct SignIn {
    pub code: String,
    device: Zeroizing<String>,
    every: Duration,
    until: Instant,
}

pub struct Token(Zeroizing<String>);

fn read(result: Result<ureq::Response, ureq::Error>) -> Option<(u16, Value)> {
    let response = match result {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(_)) => return None,
    };
    let status = response.status();
    let text = response.into_string().ok()?;
    Some((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn word(value: &Value, name: &str) -> Result<String> {
    Ok(value[name].as_str().with_context(|| format!("GitHub's answer has no {name}"))?.to_string())
}

fn reason(status: u16, answer: &Value) -> String {
    let said = [&answer["errors"][0]["message"], &answer["error_description"], &answer["message"], &answer["error"]];
    said.iter()
        .find_map(|said| said.as_str())
        .map_or(format!("it answered {status}"), |said| said.trim_end_matches('.').into())
}

impl GitHub {
    pub fn nod() -> Self {
        Self::at("https://github.com", "https://api.github.com", CLIENT_ID)
    }

    pub fn at(site: &str, api: &str, client: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .redirects(0)
            .user_agent("Nod")
            .build();
        Self { agent, site: site.into(), api: api.into(), client: client.into() }
    }

    fn login(&self, path: &str, form: &[(&str, &str)]) -> Option<(u16, Value)> {
        read(self.agent.post(&format!("{}/login/{path}", self.site)).set("Accept", "application/json").send_form(form))
    }

    fn call(&self, method: &str, path: &str, token: &Token) -> ureq::Request {
        self.agent
            .request(method, &format!("{}{path}", self.api))
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2026-03-10")
            .set("Authorization", &format!("Bearer {}", *token.0))
    }

    pub fn start(&self) -> Result<SignIn> {
        let answer = self.login("device/code", &[("client_id", &self.client)]);
        let (status, answer) = answer.context("GitHub could not be reached")?;
        ensure!(
            status == 200 && answer["error"].is_null(),
            "GitHub did not start the sign-in: {}",
            reason(status, &answer)
        );
        Ok(SignIn {
            code: word(&answer, "user_code")?,
            device: Zeroizing::new(word(&answer, "device_code")?),
            every: Duration::from_secs(answer["interval"].as_u64().unwrap_or(5)),
            until: Instant::now() + Duration::from_secs(answer["expires_in"].as_u64().unwrap_or(900)),
        })
    }

    pub fn wait(&self, sign_in: SignIn, stop: &AtomicBool) -> Result<Option<Token>> {
        let mut every = sign_in.every;
        loop {
            let next = Instant::now() + every.max(TURN);
            while Instant::now() < next {
                std::thread::sleep(TURN);
                if stop.load(Ordering::SeqCst) {
                    return Ok(None);
                }
            }
            ensure!(Instant::now() < sign_in.until, "The code has run out, so nothing changed on GitHub");
            let form = [("client_id", self.client.as_str()), ("device_code", &sign_in.device), ("grant_type", GRANT)];
            // A connection that drops for a moment is no reason to start over.
            let Some((status, answer)) = self.login("oauth/access_token", &form).filter(|(status, _)| *status < 500)
            else {
                continue;
            };
            match answer["error"].as_str() {
                None => return Ok(Some(Token(Zeroizing::new(word(&answer, "access_token")?)))),
                Some("authorization_pending") => {}
                Some("slow_down") => {
                    every = answer["interval"].as_u64().map_or(every + Duration::from_secs(5), Duration::from_secs);
                }
                Some("expired_token") => bail!("The code has run out, so nothing changed on GitHub"),
                Some("access_denied") => bail!("The sign-in was cancelled on GitHub, so nothing changed there"),
                Some(_) => bail!("GitHub did not finish the sign-in: {}", reason(status, &answer)),
            }
        }
    }

    pub fn add(&self, token: &Token, keys: &[(String, String)], mut there: impl FnMut(&str)) -> Result<usize> {
        let had = self.signing_keys(token)?;
        let mut added = 0;
        for (name, line) in keys {
            // GitHub may give a key back with or without the comment at its end.
            let blob = line.split(' ').nth(1).context("one of the keys cannot be read")?;
            if !had.iter().any(|(_, had)| had.split(' ').any(|part| part == blob)) {
                let body = json!({ "title": format!("Nod on {name}"), "key": line }).to_string();
                let request =
                    self.call("POST", "/user/ssh_signing_keys", token).set("Content-Type", "application/json");
                let (status, answer) = read(request.send_string(&body)).context("GitHub could not be reached")?;
                ensure!(status == 201, "GitHub did not take the key of {name}: {}", reason(status, &answer));
                added += 1;
            }
            there(line);
        }
        Ok(added)
    }

    pub fn remove(&self, token: &Token, keys: &[String], mut gone: impl FnMut(&str)) -> Result<usize> {
        let had = self.signing_keys(token)?;
        let mut removed = 0;
        for key in keys {
            for (id, _) in
                had.iter().filter(|(_, line)| PublicKey::from_line(line).is_ok_and(|had| had.fingerprint() == *key))
            {
                let request = self.call("DELETE", &format!("/user/ssh_signing_keys/{id}"), token);
                let (status, answer) = read(request.call()).context("GitHub could not be reached")?;
                ensure!(matches!(status, 204 | 404), "GitHub did not remove a key: {}", reason(status, &answer));
                removed += usize::from(status == 204);
            }
            gone(key);
        }
        Ok(removed)
    }

    fn signing_keys(&self, token: &Token) -> Result<Vec<(u64, String)>> {
        let mut keys = Vec::new();
        for page in 1.. {
            let path = format!("/user/ssh_signing_keys?per_page={PER_PAGE}&page={page}");
            let (status, answer) =
                read(self.call("GET", &path, token).call()).context("GitHub could not be reached")?;
            let some = answer.as_array().filter(|_| status == 200);
            let some = some.with_context(|| format!("GitHub did not show its keys: {}", reason(status, &answer)))?;
            keys.extend(some.iter().filter_map(|key| Some((key["id"].as_u64()?, key["key"].as_str()?.to_string()))));
            if some.len() < PER_PAGE {
                break;
            }
        }
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Phone;
    use crate::testing::FakeGitHub;

    fn key(name: &str, blob: &str) -> (String, String) {
        (name.into(), format!("ecdsa-sha2-nistp256 {blob}"))
    }

    fn sign_in(github: &GitHub) -> Token {
        github.wait(github.start().unwrap(), &AtomicBool::new(false)).unwrap().unwrap()
    }

    #[test]
    fn the_owner_types_a_code_and_the_missing_keys_are_added() {
        let fake = FakeGitHub::start();
        fake.has("ecdsa-sha2-nistp256 AAAApc a comment");
        fake.say(&["authorization_pending", "authorization_pending"]);
        let github = fake.client();
        assert_eq!(github.start().unwrap().code, "WDJB-MJHT");
        let token = sign_in(&github);
        let mut there = Vec::new();
        let keys = [key("PC", "AAAApc"), key("Phone", "AAAAone"), key("Phone (batches)", "AAAAtwo")];
        assert_eq!(github.add(&token, &keys, |line| there.push(line.to_string())).unwrap(), 2);
        assert_eq!(there, keys.clone().map(|(_, line)| line));
        assert_eq!(
            fake.added(),
            [
                ("Nod on Phone".to_string(), keys[1].1.clone()),
                ("Nod on Phone (batches)".to_string(), keys[2].1.clone())
            ]
        );
        assert_eq!(github.add(&token, &keys, |_| {}).unwrap(), 0, "a second time adds nothing");
    }

    #[test]
    fn only_the_named_keys_are_removed() {
        let fake = FakeGitHub::start();
        let line = || Phone::from_hello(&crate::testing::hello("Any"), 1).unwrap().sign;
        let [other, one, two, never] = [line(), line(), line(), line()];
        for key in [&other, &format!("{one} a comment"), &two, &"ssh-ed25519 AAAAodd".to_string()] {
            fake.has(key);
        }
        let print = |line: &str| PublicKey::from_line(line).unwrap().fingerprint();
        let github = fake.client();
        let token = sign_in(&github);
        let keys = [print(&one), print(&two), print(&never)];
        let mut gone = Vec::new();
        assert_eq!(github.remove(&token, &keys, |key| gone.push(key.to_string())).unwrap(), 2);
        assert_eq!(gone, keys, "one that was not there is gone too");
        assert_eq!(fake.keys(), [other, "ssh-ed25519 AAAAodd".into()]);
        assert_eq!(github.remove(&token, &keys, |_| {}).unwrap(), 0);
    }

    #[test]
    fn a_full_page_of_keys_is_followed_by_the_next() {
        let fake = FakeGitHub::start();
        for number in 0..PER_PAGE {
            fake.has(&format!("ssh-ed25519 AAAA{number}"));
        }
        fake.has("ecdsa-sha2-nistp256 AAAApc");
        let github = fake.client();
        assert_eq!(github.add(&sign_in(&github), &[key("PC", "AAAApc")], |_| {}).unwrap(), 0);
    }

    #[test]
    fn a_refusal_says_why_and_keeps_what_was_added_before_it() {
        let fake = FakeGitHub::start();
        let github = fake.client();
        fake.refuse("AAAAtaken", "key is already in use");
        let mut there = Vec::new();
        let keys = [key("PC", "AAAApc"), key("Phone", "AAAAtaken")];
        let said = github.add(&sign_in(&github), &keys, |line| there.push(line.to_string())).unwrap_err();
        assert_eq!(said.to_string(), "GitHub did not take the key of Phone: key is already in use");
        assert_eq!(there, [keys[0].1.clone()]);
    }

    #[test]
    fn a_sign_in_that_does_not_happen_ends_with_a_reason() {
        let fake = FakeGitHub::start();
        let github = fake.client();
        for (error, words) in [
            ("expired_token", "The code has run out"),
            ("access_denied", "cancelled on GitHub"),
            ("incorrect_client_credentials", "GitHub did not finish the sign-in"),
        ] {
            fake.say(&[error]);
            let said = github.wait(github.start().unwrap(), &AtomicBool::new(false)).err().unwrap().to_string();
            assert!(said.contains(words), "{said}");
        }
        fake.say(&["authorization_pending"]);
        assert!(github.wait(github.start().unwrap(), &AtomicBool::new(true)).unwrap().is_none(), "stopped");
        let nowhere = GitHub::at("http://127.0.0.1:9", "http://127.0.0.1:9", "x");
        assert_eq!(nowhere.start().err().unwrap().to_string(), "GitHub could not be reached");
    }

    #[test]
    fn it_asks_less_often_when_told_to() {
        let fake = FakeGitHub::start();
        fake.say(&["slow_down"]);
        let github = fake.client();
        let began = Instant::now();
        sign_in(&github);
        assert!(began.elapsed() >= Duration::from_secs(1));
    }
}
