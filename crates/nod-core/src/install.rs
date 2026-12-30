use crate::devices::Devices;
use crate::fsutil;
use crate::paths::Paths;
use crate::quiet;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const PROGRAM: &str = "gpg.ssh.program";
const SIGNERS: &str = "gpg.ssh.allowedSignersFile";
const KEY: &str = "user.signingkey";
const HELPER: &str = "nod-sign.exe";
const BEGIN: &str = "# Nod begin: these lines are kept up to date by Nod";
const FINISH: &str = "# Nod end";

pub struct RunOutput {
    pub status: i32,
    pub stdout: String,
}

pub trait Runner {
    fn run(&self, program: &str, args: &[&str]) -> Result<RunOutput>;
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<RunOutput> {
        let output = quiet(program).args(args).output().with_context(|| format!("running {program}"))?;
        Ok(RunOutput {
            status: output.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Install {
    pub installed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh_keygen: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_signers: Option<PathBuf>,
    pub before: BTreeMap<String, String>,
    pub ours: BTreeMap<String, String>,
}

impl Install {
    pub fn load(paths: &Paths) -> Result<Self> {
        fsutil::load_toml(&paths.install_file())
    }
}

fn slashes(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn names_file(path: &str, file: &str) -> bool {
    Path::new(path).file_name().is_some_and(|name| name.eq_ignore_ascii_case(file))
}

// Git's global settings, read in one go: starting git once for each of them takes a moment.
#[derive(Debug, Default)]
pub struct GitConfig(BTreeMap<String, String>);

impl GitConfig {
    pub fn read(runner: &dyn Runner) -> Result<Self> {
        let output = runner.run("git", &["config", "--global", "-z", "--get-regexp", "."])?;
        // 1 is what git says when there are none.
        ensure!(matches!(output.status, 0 | 1), "`git config --global` failed with code {}", output.status);
        let entries = output.stdout.split_terminator('\0').map(|entry| entry.split_once('\n').unwrap_or((entry, "")));
        Ok(Self(entries.map(|(name, value)| (name.to_string(), value.to_string())).collect()))
    }

    // Git lists names in small letters.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(&name.to_ascii_lowercase()).map(String::as_str)
    }

    pub fn email(&self) -> Option<&str> {
        self.get("user.email")
    }
}

fn set_git(runner: &dyn Runner, name: &str, value: Option<&str>) -> Result<()> {
    let (args, fine): (Vec<&str>, &[i32]) = match value {
        Some(value) => (vec!["config", "--global", name, value], &[0]),
        // 5 is what git says when there was nothing to remove.
        None => (vec!["config", "--global", "--unset", name], &[0, 5]),
    };
    let code = runner.run("git", &args)?.status;
    ensure!(fine.contains(&code), "`git {}` failed with code {code}", args.join(" "));
    Ok(())
}

fn with_part(text: &str, lines: &str) -> String {
    let mut out = String::new();
    let mut ours = false;
    for line in text.lines() {
        match line.trim() {
            BEGIN => ours = true,
            FINISH if ours => ours = false,
            _ if !ours => {
                out.push_str(line);
                out.push('\n');
            }
            _ => {}
        }
    }
    if !lines.is_empty() {
        out.push_str(&format!("{BEGIN}\n{lines}{FINISH}\n"));
    }
    out
}

pub fn refresh(runner: &dyn Runner, paths: &Paths) -> Result<()> {
    let devices = Devices::load(paths)?;
    let git = GitConfig::read(runner).unwrap_or_default();
    let lines = devices.allowed_signers(git.email().unwrap_or_default());
    fsutil::write_atomic(&paths.allowed_signers_file(), lines.as_bytes())?;
    if let Some(own) = Install::load(paths)?.own_signers {
        let text = fsutil::read_if_there(&own)?.unwrap_or_default();
        fsutil::write_atomic(&own, with_part(&text, &lines).as_bytes())?;
    }
    let key = devices.main_key().map(|line| format!("{line} nod\n")).unwrap_or_default();
    fsutil::write_atomic(&paths.signing_key_file(), key.as_bytes())?;
    Ok(())
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/").zip(std::env::var_os("USERPROFILE").or(std::env::var_os("HOME"))) {
        Some((rest, home)) => PathBuf::from(home).join(rest),
        None => PathBuf::from(path),
    }
}

pub fn install(runner: &dyn Runner, paths: &Paths, helper: &Path) -> Result<()> {
    ensure!(Devices::load(paths)?.main_key().is_some(), "there is no key to sign with yet");
    ensure!(helper.is_file(), "{} is missing", helper.display());
    let git = GitConfig::read(runner)?;
    let mut install = Install::load(paths)?;
    if !install.installed {
        install = Install { installed: true, ..Install::default() };
        if let Some(program) = git.get(PROGRAM).filter(|program| !names_file(program, HELPER)) {
            install.ssh_keygen = Some(PathBuf::from(program));
        }
        if let Some(own) = git.get(SIGNERS) {
            let own = expand_home(own);
            if own != paths.allowed_signers_file() {
                install.own_signers = Some(own);
            }
        }
    }
    let signers = install.own_signers.clone().unwrap_or_else(|| paths.allowed_signers_file());
    let wanted = [
        ("gpg.format", "ssh".to_string()),
        (PROGRAM, slashes(helper)),
        (KEY, slashes(&paths.signing_key_file())),
        (SIGNERS, slashes(&signers)),
        ("commit.gpgsign", "true".to_string()),
        ("tag.gpgsign", "true".to_string()),
    ];
    for (name, value) in &wanted {
        let now = git.get(name);
        if now != install.ours.get(*name).map(String::as_str) {
            match now {
                Some(now) => install.before.insert(name.to_string(), now.to_string()),
                None => install.before.remove(*name),
            };
        }
        install.ours.insert(name.to_string(), value.clone());
    }
    // Written before git is touched, so that a failure below never forgets the old settings.
    fsutil::change_toml(&paths.install_file(), |file: &mut Install| {
        *file = install.clone();
        Ok(())
    })?;
    refresh(runner, paths)?;
    for (name, value) in &wanted {
        set_git(runner, name, Some(value))?;
    }
    Ok(())
}

// Settings the owner has changed since are left as they are, and named.
pub fn uninstall(runner: &dyn Runner, paths: &Paths) -> Result<Vec<String>> {
    let install = Install::load(paths)?;
    let mut left_alone = Vec::new();
    if !install.installed {
        return Ok(left_alone);
    }
    let git = GitConfig::read(runner)?;
    for (name, ours) in &install.ours {
        if git.get(name) == Some(ours.as_str()) {
            set_git(runner, name, install.before.get(name).map(String::as_str))?;
        } else {
            left_alone.push(name.clone());
        }
    }
    if let Some(own) = &install.own_signers {
        if let Some(text) = fsutil::read_if_there(own)? {
            fsutil::write_atomic(own, with_part(&text, "").as_bytes())?;
        }
    }
    fsutil::change_toml(&paths.install_file(), |file: &mut Install| {
        *file = Install::default();
        Ok(())
    })?;
    Ok(left_alone)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    NotInstalled,
    Fine,
    Changed(Vec<String>),
}

pub fn health(git: &GitConfig, paths: &Paths) -> Result<Health> {
    let install = Install::load(paths)?;
    if !install.installed {
        return Ok(Health::NotInstalled);
    }
    let changed: Vec<_> = install
        .ours
        .iter()
        .filter(|(name, ours)| git.get(name) != Some(ours.as_str()))
        .map(|(name, _)| name.clone())
        .collect();
    Ok(if changed.is_empty() { Health::Fine } else { Health::Changed(changed) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Phone;
    use crate::testing::{hello, FakeGit, Repo};

    struct InRepo<'a>(&'a Repo);

    impl Runner for InRepo<'_> {
        fn run(&self, _: &str, args: &[&str]) -> Result<RunOutput> {
            let output = self.0.command().args(args).output()?;
            Ok(RunOutput { status: output.status.code().unwrap(), stdout: String::from_utf8(output.stdout)? })
        }
    }

    #[test]
    fn gits_settings_are_read_the_way_git_reads_them() {
        let repo = Repo::new();
        let file = repo.dir.path().join("gitconfig");
        let read = |text: &str| {
            std::fs::write(&file, text).unwrap();
            GitConfig::read(&InRepo(&repo)).unwrap()
        };
        assert!(read("").0.is_empty());
        let git = read("[user]\n\temail = first\n\temail = last\n\tname = \"two\\nlines\"\n[Gpg \"ssh\"]\n\tallowedSignersFile = C:/a b\n[commit]\n\tgpgSign\n");
        assert_eq!(git.email(), Some("last"));
        assert_eq!(git.get("user.name"), Some("two\nlines"));
        assert_eq!(git.get(SIGNERS), Some("C:/a b"));
        assert_eq!(git.get("commit.gpgsign"), Some(""));
        assert_eq!(git.get("tag.gpgsign"), None);
    }

    fn set() -> (tempfile::TempDir, Paths, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        let helper = dir.path().join("nod-sign.exe");
        std::fs::write(&helper, "").unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.push(Phone::from_hello(&hello("Phone"), 1).unwrap());
            Ok(())
        })
        .unwrap();
        (dir, paths, helper)
    }

    #[test]
    fn git_is_pointed_at_nod_and_put_back_exactly() {
        let (_dir, paths, helper) = set();
        let before = [("user.email", "me@example.com"), ("user.signingkey", "ABC"), ("commit.gpgsign", "false")];
        let git = FakeGit::with(&before);
        install(&git, &paths, &helper).unwrap();
        assert_eq!(git.get("gpg.format").as_deref(), Some("ssh"));
        assert_eq!(git.get("commit.gpgsign").as_deref(), Some("true"));
        assert!(git.get(PROGRAM).unwrap().ends_with("/nod-sign.exe"));
        assert_eq!(health(&GitConfig::read(&git).unwrap(), &paths).unwrap(), Health::Fine);
        let signers = std::fs::read_to_string(paths.allowed_signers_file()).unwrap();
        assert!(signers.starts_with("me@example.com "));
        assert!(std::fs::read_to_string(paths.signing_key_file()).unwrap().starts_with("ecdsa-sha2-nistp256 "));

        install(&git, &paths, &helper).unwrap();
        assert!(uninstall(&git, &paths).unwrap().is_empty());
        assert_eq!(git.all(), FakeGit::with(&before).all());
        assert_eq!(health(&GitConfig::read(&git).unwrap(), &paths).unwrap(), Health::NotInstalled);
    }

    #[test]
    fn a_setting_changed_since_is_noticed_and_not_undone() {
        let (_dir, paths, helper) = set();
        let git = FakeGit::with(&[]);
        install(&git, &paths, &helper).unwrap();
        git.set("gpg.format", "openpgp");
        assert_eq!(
            health(&GitConfig::read(&git).unwrap(), &paths).unwrap(),
            Health::Changed(vec!["gpg.format".into()])
        );
        assert_eq!(uninstall(&git, &paths).unwrap(), ["gpg.format"]);
        assert_eq!(git.all(), [("gpg.format".to_string(), "openpgp".to_string())].into());
    }

    #[test]
    fn a_list_of_signers_the_owner_already_had_is_added_to() {
        let (dir, paths, helper) = set();
        let own = dir.path().join("my_signers");
        std::fs::write(&own, "friend@example.com ssh-ed25519 AAAA\n").unwrap();
        let git = FakeGit::with(&[(SIGNERS, &slashes(&own))]);
        install(&git, &paths, &helper).unwrap();
        refresh(&git, &paths).unwrap();
        let text = std::fs::read_to_string(&own).unwrap();
        assert!(text.starts_with("friend@example.com "));
        assert_eq!(text.matches(BEGIN).count(), 1);
        assert_eq!(text.lines().count(), 5);
        uninstall(&git, &paths).unwrap();
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "friend@example.com ssh-ed25519 AAAA\n");
        assert_eq!(git.get(SIGNERS), Some(slashes(&own)));
    }

    #[test]
    fn nothing_is_touched_without_a_key_or_the_helper() {
        let (dir, paths, helper) = set();
        let git = FakeGit::with(&[]);
        assert!(install(&git, &paths, &dir.path().join("gone.exe")).is_err());
        Devices::change(&paths, |devices| {
            devices.phones.clear();
            Ok(())
        })
        .unwrap();
        assert!(install(&git, &paths, &helper).is_err());
        assert!(git.all().is_empty());
        assert!(!paths.install_file().exists());
    }
}
