use anyhow::{bail, ensure, Context, Result};
use nod_core::audit::AuditLog;
use nod_core::batch::Batches;
use nod_core::check::{check as look, Verdict};
use nod_core::devices::{remove_phone, Devices, Phone};
use nod_core::install::{self, GitConfig, Health, SystemRunner};
use nod_core::link::{say_unlinked, test_phone};
use nod_core::now;
use nod_core::paths::Paths;
use nod_core::reset;
use nod_core::settings::{self, Settings};
use nod_protocol::sshsig::PublicKey;
use nod_protocol::unhex;
use nod_windows::cred::CredentialManagerStore;
use nod_windows::{hello, pc_name};
use std::path::PathBuf;

pub fn helper() -> Result<PathBuf> {
    let helper = std::env::current_exe()?.with_file_name("nod-sign.exe");
    ensure!(helper.exists(), "{} is missing; keep nod.exe and nod-sign.exe together", helper.display());
    Ok(helper)
}

pub fn turn_on(paths: &Paths) -> Result<()> {
    ensure!(Devices::load(paths)?.main_key().is_some(), "make a key for this PC or link a phone first");
    install::install(&SystemRunner, paths, &helper()?)?;
    let _ = AuditLog::new(paths).event(now(), "on", "");
    Ok(())
}

pub fn turn_off(paths: &Paths) -> Result<Vec<String>> {
    let left_alone = install::uninstall(&SystemRunner, paths)?;
    let _ = AuditLog::new(paths).event(now(), "off", "");
    Ok(left_alone)
}

pub fn unlink(paths: &Paths, id: &str) -> Result<Phone> {
    if let Some(phone) = Devices::load(paths)?.phone(id) {
        say_unlinked(&CredentialManagerStore, phone);
    }
    let phone = remove_phone(paths, &CredentialManagerStore, id)?;
    let _ = Batches::new(paths.batch_file()).end();
    install::refresh(&SystemRunner, paths)?;
    let _ = AuditLog::new(paths).event(now(), "unlinked", &phone.name);
    Ok(phone)
}

pub fn start_over(paths: &Paths) -> Result<Vec<String>> {
    let devices = Devices::load(paths).unwrap_or_default();
    let left_alone = install::uninstall(&SystemRunner, paths)?;
    devices.phones.iter().for_each(|phone| say_unlinked(&CredentialManagerStore, phone));
    reset::erase(paths, &CredentialManagerStore)?;
    // Only the key these files name: another copy of Nod may have its own.
    if let Some(id) = devices.pc.and_then(|pc| unhex(&pc.passkey).ok()) {
        hello::forget(&id).context("Everything else is erased, but Windows still has this PC's key")?;
    }
    Ok(left_alone)
}

pub fn install() -> Result<()> {
    turn_on(&Paths::from_env()?)?;
    println!("Git now asks Nod to sign every commit and tag.");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let left_alone = turn_off(&Paths::from_env()?)?;
    println!("Git is back to how it was before Nod.");
    if !left_alone.is_empty() {
        println!("Left alone, because you changed them since: {}", left_alone.join(", "));
    }
    Ok(())
}

pub fn status() -> Result<()> {
    let paths = Paths::from_env()?;
    let devices = Devices::load(&paths)?;
    let settings = Settings::load(&paths)?;
    match install::health(&GitConfig::read(&SystemRunner)?, &paths)? {
        Health::NotInstalled => println!("Git: does not use Nod. Run `nod install`."),
        Health::Fine => println!("Git: asks Nod to sign"),
        Health::Changed(names) => {
            println!("Git: changed since Nod was set up ({}). Run `nod install`.", names.join(", "))
        }
    }
    match &devices.pc {
        Some(pc) => println!("This PC: signs as {}", pc.name),
        None => println!("This PC: has no signing key"),
    }
    println!("Windows Hello: {}", if hello::is_set_up() { "set up" } else { "not set up" });
    if devices.phones.is_empty() {
        println!("Phone: none linked");
    }
    for phone in &devices.phones {
        let state = if phone.works { "works" } else { "has not signed a test yet" };
        println!("Phone: {}, {state}", phone.name);
    }
    println!("Time to answer: {} s", settings.limit_secs);
    if let Some(open) = Batches::new(paths.batch_file()).active(now()) {
        println!("Batch: up to {} more commits in {}", open.batch.left, open.repo.display());
    }
    Ok(())
}

pub fn check(range: Option<&str>) -> Result<()> {
    let checks = look(&std::env::current_dir()?, range, &Devices::load(&Paths::from_env()?)?)?;
    let what = if range.is_some() { "in your name there" } else { "in your name that is not pushed yet" };
    let astray: Vec<_> = checks.astray().collect();
    for (verdict, title) in [
        (Verdict::Unsigned, "Not signed:"),
        (Verdict::OtherKey, "Signed with a key that is not linked to Nod now:"),
        (Verdict::Unreadable, "Not readable as a commit:"),
    ] {
        let these: Vec<_> = astray.iter().filter(|commit| commit.verdict == verdict).collect();
        if !these.is_empty() {
            println!("{title}");
        }
        for commit in these {
            println!("  {}  {}", &commit.id[..commit.id.len().min(10)], commit.subject);
        }
    }
    let short = "there are more commits than this looks at in one go; name a shorter range to see the rest";
    match (checks.mine.len(), astray.len()) {
        (_, 0) if checks.cut => bail!("nothing is wrong so far, but {short}"),
        (0, _) => println!("There is no commit {what}."),
        (1, 0) => println!("The one commit {what} was signed through Nod."),
        (all, 0) => println!("Every commit {what} was signed through Nod, {all} in all."),
        (all, astray) => bail!("{astray} of {all} commits in your name did not come through Nod"),
    }
    Ok(())
}

pub fn key_line(line: &str, name: &str) -> String {
    format!("{line} Nod on {name}")
}

pub fn fingerprint(line: &str) -> String {
    PublicKey::from_line(line).map(|key| key.fingerprint()).unwrap_or_default()
}

pub fn keys() -> Result<()> {
    let devices = Devices::load(&Paths::from_env()?)?;
    ensure!(devices.main_key().is_some(), "there are no keys yet");
    for (name, line) in devices.all_keys() {
        println!("{}", key_line(line, &name));
    }
    Ok(())
}

pub fn config_get(name: &str) -> Result<()> {
    println!("{}", Settings::load(&Paths::from_env()?)?.get(name)?);
    Ok(())
}

pub fn config_set(name: &str, value: &str) -> Result<()> {
    let paths = Paths::from_env()?;
    settings::change(&paths, now(), name, value)?;
    println!("{name} = {}", Settings::load(&paths)?.get(name)?);
    Ok(())
}

fn pick(devices: &Devices, name: Option<&str>) -> Result<Phone> {
    let fits: Vec<&Phone> =
        devices.phones.iter().filter(|phone| name.is_none_or(|name| phone.name.eq_ignore_ascii_case(name))).collect();
    match fits[..] {
        [] if devices.phones.is_empty() => bail!("no phone is linked"),
        [] => bail!("no linked phone has that name"),
        [phone] => Ok(phone.clone()),
        _ => bail!("say which phone: {}", fits.iter().map(|phone| phone.name.as_str()).collect::<Vec<_>>().join(", ")),
    }
}

pub fn phone_test(name: Option<&str>) -> Result<()> {
    let paths = Paths::from_env()?;
    let phone = pick(&Devices::load(&paths)?, name)?;
    println!("Sending a test commit to {}. Approve it there.", phone.name);
    test_phone(&paths, &CredentialManagerStore, &phone.id, &pc_name(), None, None, None)?;
    println!("{} signed it, and the signature is good.", phone.name);
    Ok(())
}

pub fn phone_unlink(name: Option<&str>) -> Result<()> {
    let paths = Paths::from_env()?;
    let phone = pick(&Devices::load(&paths)?, name)?;
    unlink(&paths, &phone.id)?;
    println!("{} can no longer approve commits here.", phone.name);
    if Devices::load(&paths)?.left_behind().iter().any(|left| left.device == phone.id) {
        println!("Its keys are still on GitHub. The Devices page of Nod can remove them.");
    }
    Ok(())
}

pub fn end_batch() -> Result<()> {
    Batches::new(Paths::from_env()?.batch_file()).end()?;
    println!("The next commit asks again.");
    Ok(())
}
