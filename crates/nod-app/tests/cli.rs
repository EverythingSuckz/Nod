use nod_core::devices::{Devices, Phone};
use nod_core::paths::Paths;
use nod_core::testing::{hello, Repo};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn nod(home: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_nod"))
        .args(args)
        .env("NOD_HOME", home)
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn link(home: &Path, name: &str) {
    Devices::change(&Paths::in_dir(home), |devices| {
        devices.phones.push(Phone::from_hello(&hello(name), 1).unwrap());
        Ok(())
    })
    .unwrap();
}

#[test]
fn with_nothing_set_up_each_command_says_what_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let (ok, text) = nod(home.path(), &["status"]);
    assert!(ok, "{text}");
    assert!(text.contains("does not use Nod") && text.contains("Phone: none linked"), "{text}");
    let (ok, text) = nod(home.path(), &["install"]);
    assert!(!ok && text.contains("make a key for this PC or link a phone first"), "{text}");
    let (ok, text) = nod(home.path(), &["phone", "test"]);
    assert!(!ok && text.contains("no phone is linked"), "{text}");
    let (ok, text) = nod(home.path(), &["keys"]);
    assert!(!ok && text.contains("no keys yet"), "{text}");
    assert!(!home.path().join("gitconfig").exists(), "git's settings were not touched");
}

#[test]
fn a_commit_that_went_round_nod_is_listed_and_fails_the_check() {
    let (home, repo) = (tempfile::tempdir().unwrap(), Repo::new());
    let check = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nod"));
        command.arg("check").args(args).current_dir(repo.path()).env("NOD_HOME", home.path());
        let out = command.output().unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
        )
    };
    repo.git(&["config", "user.email", "alex@example.com"]);
    let (ok, text) = check(&[]);
    assert!(!ok && text.contains("there are no commits here"), "{text}");
    repo.write("a.txt", "one\n");
    repo.commit("Sneaky");
    let (ok, text) = check(&[]);
    assert!(!ok && text.contains("Not signed:") && text.contains("  Sneaky"), "{text}");
    assert!(text.contains("1 of 1 commits in your name did not come through Nod"), "{text}");
    let (ok, text) = check(&["HEAD..HEAD"]);
    assert!(ok && text.contains("There is no commit in your name there."), "{text}");
}

#[test]
fn linked_phones_are_listed_and_picked_by_name() {
    let home = tempfile::tempdir().unwrap();
    link(home.path(), "Phone (2)");
    link(home.path(), "Tablet");
    let (ok, text) = nod(home.path(), &["status"]);
    assert!(ok && text.contains("Phone (2), has not signed a test yet"), "{text}");
    let (ok, text) = nod(home.path(), &["keys"]);
    assert!(ok, "{text}");
    assert_eq!(text.lines().count(), 4);
    assert!(text.lines().all(|line| line.starts_with("ecdsa-sha2-nistp256 ") && line.contains(" Nod on ")), "{text}");
    let (ok, text) = nod(home.path(), &["phone", "test"]);
    assert!(!ok && text.contains("say which phone: Phone (2), Tablet"), "{text}");
    let (ok, text) = nod(home.path(), &["phone", "test", "Watch"]);
    assert!(!ok && text.contains("no linked phone has that name"), "{text}");
}

#[test]
fn settings_are_checked_before_they_are_kept() {
    let home = tempfile::tempdir().unwrap();
    assert!(nod(home.path(), &["config", "set", "limit_secs", "200"]).0);
    assert!(!nod(home.path(), &["config", "set", "limit_secs", "5"]).0);
    assert_eq!(nod(home.path(), &["config", "get", "limit_secs"]).1.trim(), "200");
    assert!(nod(home.path(), &["config", "set", "relays", "relay.example.com"]).0);
    assert_eq!(nod(home.path(), &["config", "get", "relays"]).1.trim(), "wss://relay.example.com");
}

#[test]
fn a_prompt_that_makes_no_sense_opens_no_window() {
    let ask = |line: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nod"))
            .arg("prompt")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(line.as_bytes()).unwrap();
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    };
    assert!(ask("not json").contains(r#""answer":"unavailable""#));
    // "aGVsbG8" is "hello", which is not a commit.
    let said = ask(r#"{"object":"aGVsbG8","facts":{},"pc":"PC","limit_secs":30}"#);
    assert!(said.contains("not a commit or a tag"), "{said}");
}
