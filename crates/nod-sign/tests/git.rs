use nod_core::devices::{Devices, Pc};
use nod_core::install::{install, RunOutput, Runner};
use nod_core::paths::Paths;
use nod_core::testing::{wait_until, Repo, SoftKey};
use nod_protocol::hex;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

struct Setup {
    repo: Repo,
    paths: Paths,
    key: String,
}

struct InRepo<'a>(&'a Repo);

impl Runner for InRepo<'_> {
    fn run(&self, _: &str, args: &[&str]) -> anyhow::Result<RunOutput> {
        let output = self.0.command().args(args).output()?;
        Ok(RunOutput { status: output.status.code().unwrap(), stdout: String::from_utf8(output.stdout)? })
    }
}

fn setup() -> Setup {
    let repo = Repo::new();
    let bin = repo.dir.path().join("bin with a space");
    std::fs::create_dir(&bin).unwrap();
    let built = PathBuf::from(env!("CARGO_BIN_EXE_nod-sign"));
    std::fs::copy(&built, bin.join("nod-sign.exe")).unwrap();
    std::fs::copy(built.with_file_name("examples").join("fake_nod.exe"), bin.join("nod.exe")).unwrap();
    let bytes: [u8; 32] = nod_protocol::hpke::KeyPair::generate().to_bytes()[..].try_into().unwrap();
    let paths = Paths::in_dir(&repo.dir.path().join("nod"));
    Devices::change(&paths, |devices| {
        devices.pc =
            Some(Pc { name: "PC".into(), sign: SoftKey::from_bytes(&bytes).passkey().line(), ..Pc::default() });
        Ok(())
    })
    .unwrap();
    repo.git(&["config", "--global", "user.email", "alex@example.com"]);
    install(&InRepo(&repo), &paths, &bin.join("nod-sign.exe")).unwrap();
    Setup { repo, paths, key: hex(&bytes) }
}

impl Setup {
    fn home(&self) -> PathBuf {
        self.paths.settings_file().with_file_name("")
    }

    fn command(&self, tap: &str, args: &[&str]) -> Command {
        let mut command = self.repo.command();
        command.args(args).env("NOD_HOME", self.home()).env("NOD_TEST_KEY", &self.key).env("NOD_TEST_TAP", tap);
        command
    }

    fn git(&self, tap: &str, args: &[&str]) -> Output {
        self.command(tap, args).output().unwrap()
    }

    fn said(&self, tap: &str, args: &[&str]) -> String {
        let output = self.git(tap, args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }
}

#[test]
fn commits_and_tags_are_signed_and_git_says_they_are_good() {
    let setup = setup();
    setup.repo.write("a.txt", "one");
    setup.said("approve", &["commit", "-q", "-m", "First"]);
    assert_eq!(setup.said("", &["log", "-1", "--format=%G? %GS %s"]), "G alex@example.com First");
    setup.said("approve", &["tag", "v1", "-m", "Version 1"]);
    let output = setup.git("", &["tag", "-v", "v1"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("Good \"git\" signature"), "{output:?}");

    for name in ["b", "c", "d"] {
        setup.repo.write(name, name);
        setup.said("approve", &["commit", "-q", "-m", name]);
    }
    setup.said("approve", &["rebase", "-q", "--force-rebase", "HEAD~3"]);
    assert_eq!(setup.said("", &["log", "-4", "--format=%G?"]).replace('\n', ""), "GGGG");
}

#[test]
fn a_denied_commit_is_not_made_and_the_reason_reaches_whoever_asked() {
    let setup = setup();
    setup.repo.write("a.txt", "one");
    let output = setup.git("deny", &["commit", "-q", "-m", "First"]);
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(said.contains("Nod: denied by the owner. Do not try again without asking them."), "{said}");
    assert!(!setup.git("", &["rev-parse", "HEAD"]).status.success());

    let output = setup.git("crash", &["commit", "-q", "-m", "First"]);
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(said.contains("nobody could be asked"), "{said}");
}

#[test]
fn nod_stops_asking_once_git_was_ended() {
    let setup = setup();
    setup.repo.write("a.txt", "one");
    setup.git("", &["add", "a.txt"]);
    // The git on the PATH may be a launcher. Ending that one leaves git itself running.
    let path = format!("{};{}", setup.repo.git(&["--exec-path"]), std::env::var("PATH").unwrap());
    let mut git = setup.command("wait", &["commit", "-q", "-m", "First"]);
    let mut git = git.env("PATH", path).stderr(Stdio::null()).spawn().unwrap();
    assert!(wait_until(Duration::from_secs(10), || setup.home().join("opened").exists()), "nobody was asked");
    git.kill().unwrap();
    git.wait().unwrap();
    assert!(wait_until(Duration::from_secs(5), || setup.home().join("closed").exists()), "it is still asking");
}

#[test]
fn a_key_that_is_not_nods_goes_to_ssh_keygen() {
    let setup = setup();
    let other = setup.repo.dir.path().join("other");
    let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&other).status().unwrap();
    assert!(made.success());
    setup.repo.write("a.txt", "one");
    let key = format!("user.signingkey={}", other.with_extension("pub").display());
    setup.said("crash", &["-c", &key, "commit", "-q", "-m", "First"]);
    assert_eq!(setup.said("", &["log", "-1", "--format=%G?"]), "U");
}
