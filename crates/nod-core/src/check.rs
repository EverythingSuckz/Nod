use crate::context::{git_fed, git_read};
use crate::devices::Devices;
use anyhow::{anyhow, ensure, Context as _, Result};
use nod_protocol::object::{self, visible};
use nod_protocol::sshsig::{self, PublicKey};
use std::path::Path;
use std::time::Duration;

const MOST: usize = 2000;
const LIMIT: Duration = Duration::from_secs(20);
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Signed(String),
    Unsigned,
    OtherKey,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub id: String,
    pub subject: String,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checks {
    pub mine: Vec<Checked>,
    pub cut: bool,
}

impl Checks {
    pub fn astray(&self) -> impl Iterator<Item = &Checked> {
        self.mine.iter().filter(|commit| !matches!(commit.verdict, Verdict::Signed(_)))
    }
}

fn verdict(stored: &[u8], keys: &[(String, PublicKey)]) -> (Verdict, Vec<u8>) {
    let (payload, signature) = object::unsigned(stored);
    let Some(armored) = signature else { return (Verdict::Unsigned, payload) };
    let by = sshsig::dearmor(&armored)
        .and_then(|envelope| keys.iter().find(|(_, key)| sshsig::verify(key, &envelope, &payload).is_ok()));
    (by.map_or(Verdict::OtherKey, |(name, _)| Verdict::Signed(name.clone())), payload)
}

fn look(id: &str, stored: &[u8], email: &str, keys: &[(String, PublicKey)]) -> Option<Checked> {
    let (verdict, payload) = verdict(stored, keys);
    let Ok(commit) = object::parse(&payload) else {
        return Some(Checked { id: id.into(), subject: String::new(), verdict: Verdict::Unreadable });
    };
    let is_me = |other: &str| other.eq_ignore_ascii_case(email);
    // One that somebody else made of the owner's work, such as GitHub, carries that one's signature.
    let mine = is_me(&commit.committer.email) || (is_me(&commit.author.email) && verdict == Verdict::Unsigned);
    mine.then(|| Checked { id: id.into(), subject: visible(commit.subject()), verdict })
}

fn read_batch(mut bytes: &[u8]) -> Option<Vec<(String, &[u8])>> {
    let mut commits = Vec::new();
    while !bytes.is_empty() {
        let end = bytes.iter().position(|b| *b == b'\n')?;
        let head = std::str::from_utf8(&bytes[..end]).ok()?;
        let [id, "commit", size] = head.split(' ').collect::<Vec<_>>()[..] else { return None };
        let (from, size) = (end + 1, size.parse::<usize>().ok()?);
        commits.push((id.to_string(), bytes.get(from..from.checked_add(size)?)?));
        bytes = bytes.get(from + size + 1..)?;
    }
    Some(commits)
}

pub fn check(cwd: &Path, range: Option<&str>, devices: &Devices) -> Result<Checks> {
    let email = git_read(cwd, &["config", "user.email"], LIMIT, 4096).map(|(bytes, _)| bytes).unwrap_or_default();
    let email = String::from_utf8_lossy(&email).trim().to_string();
    ensure!(!email.is_empty(), "git does not know your email address here; set user.email first");

    let most = format!("--max-count={}", MOST + 1);
    let mut list = vec!["rev-list", &most];
    match range {
        Some(range) => list.extend(["--end-of-options", range, "--"]),
        None => list.extend(["HEAD", "--not", "--remotes", "--"]),
    }
    let (ids, _) = git_read(cwd, &list, LIMIT, MAX_BYTES).ok_or_else(|| match range {
        Some(range) => anyhow!("git knows no commits called {range} here"),
        None => anyhow!("there are no commits here, or this is not a git repository"),
    })?;
    let ids: Vec<&[u8]> = ids.split_inclusive(|b| *b == b'\n').collect();
    let cut = ids.len() > MOST;
    let wanted = ids[..ids.len().min(MOST)].concat();

    let batch = ["cat-file", "--batch"];
    let (bytes, too_much) = git_fed(cwd, &batch, wanted, LIMIT, MAX_BYTES).context("git could not read the commits")?;
    ensure!(!too_much, "that is too much to look at in one go; name a shorter range");
    let commits = read_batch(&bytes).context("git could not read the commits")?;

    let keys: Vec<(String, PublicKey)> = devices
        .all_keys()
        .into_iter()
        .filter_map(|(name, line)| Some((name, PublicKey::from_line(line).ok()?)))
        .collect();
    let mine = commits.iter().filter_map(|(id, stored)| look(id, stored, &email, &keys)).collect();
    Ok(Checks { mine, cut })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Pc;
    use crate::testing::{Repo, SoftKey};

    fn setup() -> (Repo, SoftKey, Devices) {
        let (repo, key) = (Repo::new(), SoftKey::new());
        let pc = Pc { name: "PC".into(), sign: key.passkey().line(), ..Pc::default() };
        repo.git(&["config", "user.email", "alex@example.com"]);
        (repo, key, Devices { pc: Some(pc), ..Devices::default() })
    }

    fn signed(repo: &Repo, key: &SoftKey, message: &str) {
        let object = repo.commit_object(message);
        let envelope = sshsig::envelope(&key.passkey(), &key.sign_as_passkey(object.raw())).unwrap();
        let file = repo.dir.path().join("signed");
        std::fs::write(&file, object.signed(&sshsig::armor(&envelope))).unwrap();
        let id = repo.git(&["hash-object", "-t", "commit", "-w", &file.to_string_lossy()]);
        repo.git(&["update-ref", "HEAD", &id]);
    }

    fn seen(checks: &Checks) -> Vec<(&str, &Verdict)> {
        checks.mine.iter().map(|commit| (commit.subject.as_str(), &commit.verdict)).collect()
    }

    #[test]
    fn a_commit_that_went_round_nod_is_found() {
        let (repo, key, devices) = setup();
        repo.write("a.txt", "one\n");
        signed(&repo, &key, "Asked");
        repo.write("a.txt", "two\n");
        repo.commit("Not asked");
        repo.write("a.txt", "three\n");
        signed(&repo, &SoftKey::new(), "Some other key");
        let checks = check(&repo.path(), None, &devices).unwrap();
        assert_eq!(
            seen(&checks),
            [
                ("Some other key", &Verdict::OtherKey),
                ("Not asked", &Verdict::Unsigned),
                ("Asked", &Verdict::Signed("PC".into())),
            ]
        );
        assert_eq!(checks.astray().count(), 2);
        assert_eq!(check(&repo.path(), Some("HEAD~2"), &devices).unwrap().astray().count(), 0);
    }

    #[test]
    fn only_what_no_remote_has_is_looked_at_and_only_what_is_the_owners() {
        let (repo, _, devices) = setup();
        repo.write("a.txt", "one\n");
        repo.commit("Pushed long ago");
        repo.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repo.write("a.txt", "two\n");
        let mut by_sam = repo.command();
        by_sam
            .args(["commit", "-qam", "By Sam"])
            .env("GIT_AUTHOR_EMAIL", "sam@example.com")
            .env("GIT_COMMITTER_EMAIL", "sam@example.com");
        assert!(by_sam.status().unwrap().success());
        assert_eq!(check(&repo.path(), None, &devices).unwrap(), Checks::default());
        repo.write("a.txt", "three\n");
        repo.commit("Mine");
        assert_eq!(seen(&check(&repo.path(), None, &devices).unwrap()), [("Mine", &Verdict::Unsigned)]);
    }

    #[test]
    fn a_name_that_looks_like_an_option_is_only_a_name() {
        let (repo, _, devices) = setup();
        repo.write("a.txt", "one\n");
        repo.commit("First");
        let error = check(&repo.path(), Some("--all"), &devices).unwrap_err().to_string();
        assert_eq!(error, "git knows no commits called --all here");
    }

    #[test]
    fn a_batch_that_does_not_add_up_is_refused() {
        assert_eq!(read_batch(b"aa commit 3\nabc\nbb commit 0\n\n").unwrap().len(), 2);
        assert!(read_batch(b"aa commit 9\nabc\n").is_none());
        assert!(read_batch(b"aa missing\n").is_none());
        assert!(read_batch(b"").unwrap().is_empty());
    }
}
