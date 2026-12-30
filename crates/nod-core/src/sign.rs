use crate::ask::{ask, Asking, Finished};
use crate::asked::take_back;
use crate::audit::{AuditLog, Outcome, Record};
use crate::batch::{Batches, Holder};
use crate::context::{self, Place};
use crate::devices::Devices;
use crate::install::Install;
use crate::paths::Paths;
use crate::prompt::LocalPrompter;
use crate::race::{End, Signature};
use crate::settings::{Ring, Settings};
use crate::store::SecretStore;
use anyhow::Result;
use nod_protocol::chain::Offer;
use nod_protocol::messages::{Facts, WhichKey, MAX_OBJECT};
use nod_protocol::object::{self, Kind, Object};
use nod_protocol::{hex, unhex};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

// How long a phone that will probably sign by itself gets before the PC asks too.
const HOLD: Duration = Duration::from_secs(6);
const REASON_MAX: usize = 300;
const BODY_KEPT: usize = 2000;
const FILES_KEPT: usize = 20;

pub trait Host {
    fn store(&self) -> &dyn SecretStore;
    fn prompter(&self) -> &dyn LocalPrompter;
    fn is_away(&self) -> bool;
    fn programs(&self) -> Vec<String>;
    fn pc_name(&self) -> String;
    fn setup_command(&self) -> String;
    // Set once nobody waits for the signature any more.
    fn stop(&self) -> Option<&AtomicBool> {
        None
    }
    // The rest is for tests.
    fn mozilla(&self) -> Option<String> {
        None
    }
    fn limit(&self) -> Option<Duration> {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SignRequest {
    pub key_file: PathBuf,
    pub buffer: PathBuf,
}

// Reads `-Y sign -n git -f <key> [-U] <file>`. Anything else is not for Nod.
pub fn parse_args(args: &[OsString]) -> Option<SignRequest> {
    let (mut action, mut namespace, mut key, mut buffer) = (None, None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let slot = match arg.to_str() {
            Some("-Y") => &mut action,
            Some("-n") => &mut namespace,
            Some("-f") => &mut key,
            Some("-U") => continue,
            Some(other) if other.starts_with('-') => return None,
            _ => {
                if buffer.replace(arg).is_some() {
                    return None;
                }
                continue;
            }
        };
        *slot = Some(args.next()?);
    }
    (action? == "sign" && namespace? == "git").then_some(SignRequest { key_file: key?.into(), buffer: buffer?.into() })
}

pub fn is_ours(paths: &Paths, key_file: &Path) -> Result<bool> {
    if key_file == paths.signing_key_file() {
        return Ok(true);
    }
    let Ok(text) = std::fs::read_to_string(key_file) else { return Ok(false) };
    Ok(Devices::load(paths)?.owns(text.lines().next().unwrap_or("")))
}

// An empty or relative entry would mean the repository git runs in.
fn on_path(path: &OsStr) -> Vec<PathBuf> {
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).map(|dir| dir.join("ssh-keygen.exe")).collect()
}

pub fn real_ssh_keygen(paths: &Paths, myself: &Path) -> Option<PathBuf> {
    let me = myself.canonicalize().ok();
    let fits = |path: &PathBuf| path.is_file() && path.canonicalize().ok() != me;
    let saved = Install::load(paths).ok().and_then(|install| install.ssh_keygen);
    let on_path = on_path(&std::env::var_os("PATH").unwrap_or_default());
    let known = ["C:/Program Files/Git/usr/bin/ssh-keygen.exe", "C:/Windows/System32/OpenSSH/ssh-keygen.exe"];
    saved.into_iter().chain(on_path).chain(known.map(PathBuf::from)).find(fits)
}

fn one_line(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line: String = object::visible(&line).chars().take(REASON_MAX).collect();
    (!line.is_empty()).then_some(line)
}

struct Job<'a> {
    host: &'a dyn Host,
    paths: &'a Paths,
    object: &'a Object,
    place: Option<Place>,
    batches: Batches,
    now: u64,
}

pub fn sign(host: &dyn Host, paths: &Paths, cwd: &Path, raw: &[u8]) -> Result<String, String> {
    let object = object::parse(raw).map_err(|e| format!("Nod: refused, because {e}. Nothing was signed."))?;
    let what = object.kind.name();
    let now = crate::now();
    let broken = |e: anyhow::Error| {
        let reason = format!("{e:#}");
        let record = Record { outcome: Some(Outcome::Failed), reason: Some(reason.clone()), ..Record::default() };
        let _ = AuditLog::new(paths).append(now, record);
        format!("Nod: {reason}. Nothing was signed.")
    };
    let settings = Settings::load(paths).map_err(broken)?;
    let devices = Devices::load(paths).map_err(broken)?;
    let job = Job {
        host,
        paths,
        object: &object,
        place: context::find_repo(cwd),
        batches: Batches::new(paths.batch_file()),
        now,
    };
    if devices.pc.is_none() && devices.phones.is_empty() {
        return Err(format!(
            "Nod: no device can approve this {what} yet. Nothing was signed.\nAsk the owner to run: {}",
            host.setup_command()
        ));
    }
    take_back(paths, host.store(), &devices);
    let facts = context::facts(cwd, job.place.as_ref(), &object, &host.programs());
    let too_big = raw.len() > MAX_OBJECT;
    if too_big && devices.pc.is_none() {
        return Err(format!("Nod: this {what} is too large to show on a phone, and this PC has no signing key."));
    }
    let ring = !too_big && (devices.pc.is_none() || settings.ring == Ring::Always || host.is_away());
    let offer = job.place.as_ref().and_then(|place| job.batches.offer(place, now));
    let offer = offer.filter(|_| object.kind == Kind::Commit);
    let open_lines = job.open_line();
    // The phone asks about a possible secret even in a batch.
    let in_batch = !open_lines.is_empty() && facts.secret.is_none();
    let hold = ring && (in_batch || job.batches.may_be_approved(&object, now));
    let done = ask(Asking {
        paths,
        store: host.store(),
        devices: &devices,
        relays: settings.relays(),
        object: &object,
        facts: facts.clone(),
        offer,
        pc: host.pc_name(),
        prompter: devices.pc.as_ref().map(|_| host.prompter()),
        hold: if hold { HOLD } else { Duration::ZERO },
        phones: if ring { devices.phones.clone() } else { Vec::new() },
        open_lines,
        note: (too_big && !devices.phones.is_empty())
            .then(|| format!("Too large for a phone, so only this PC can approve this {what}.")),
        limit: host.limit().unwrap_or(Duration::from_secs(settings.limit_secs)),
        test: false,
        stop: host.stop(),
        watch: None,
        mozilla: host.mozilla(),
    });
    job.settle(done, offer, facts)
}

impl Job<'_> {
    fn open_line(&self) -> Vec<(String, [u8; 32])> {
        let Some(place) = &self.place else { return Vec::new() };
        let Some(open) = self.batches.covering(place, self.object, self.now) else { return Vec::new() };
        let Holder { phone, listen } = open.holder;
        unhex(&listen).ok().and_then(|listen| Some((phone, listen.try_into().ok()?))).into_iter().collect()
    }

    fn record(&self, facts: Facts) -> Record {
        let body: String = object::visible(self.object.body()).chars().take(BODY_KEPT).collect();
        Record {
            subject: Some(object::visible(self.object.subject())),
            body: Some(body).filter(|body| !body.is_empty()),
            changed: facts.changed,
            files: facts.files.iter().take(FILES_KEPT).map(|file| object::visible(file)).collect(),
            lines: facts.lines.into_iter().take(FILES_KEPT).collect(),
            tag: self.object.tag.as_deref().map(object::visible),
            author: Some(object::visible(&self.object.author.name)),
            repo: facts.repo,
            folder: self.place.as_ref().map(|place| place.root.clone()),
            branch: facts.branch,
            program: facts.program,
            parent_unsigned: facts.parent_unsigned,
            ..Record::default()
        }
    }

    fn log(&self, record: Record) {
        let _ = AuditLog::new(self.paths).append(crate::now(), record);
    }

    fn remember(&self, signature: &Signature, id: &str, offer: Option<Offer>, line: Option<(String, [u8; 32])>) {
        let Some(place) = &self.place else { return };
        let now = crate::now();
        let ongoing = self.batches.covering(place, self.object, now);
        self.batches.approved(place, now);
        let Some((phone, listen)) = line else { return };
        match ongoing {
            Some(_) if signature.key == WhichKey::Batch => {
                if self.batches.take(place, self.object, now) {
                    self.batches.signed(self.object, id.to_string(), now);
                }
            }
            _ => {
                if let (true, Some(offer)) = (signature.batch, offer) {
                    let holder = Holder { phone, listen: hex(&listen) };
                    let _ = self.batches.open(holder, place, offer, self.object, id.to_string(), now);
                }
            }
        }
    }

    fn settle(&self, done: Finished, offer: Option<Offer>, facts: Facts) -> Result<String, String> {
        let what = self.object.kind.name();
        let nothing = if self.object.kind == Kind::Commit { "Nothing was committed." } else { "No tag was made." };
        let record = Record { devices: done.notes, ..self.record(facts) };
        match done.end {
            End::Signed(signature) => {
                let id = self.object.signed_id(&signature.armored);
                self.remember(&signature, &id, offer, done.line);
                self.batches.set_late(self.object, false, crate::now());
                self.log(Record {
                    outcome: Some(Outcome::Signed),
                    id: Some(id),
                    signed_by: done.by,
                    key: Some(signature.public.fingerprint()),
                    batch: signature.batch,
                    ..record
                });
                Ok(signature.armored)
            }
            End::Denied { reason, .. } => {
                let reason = reason.as_deref().and_then(one_line);
                let _ = self.batches.end();
                self.batches.set_late(self.object, false, crate::now());
                self.log(Record { outcome: Some(Outcome::Denied), reason: reason.clone(), ..record });
                Err(match reason {
                    Some(reason) => format!(
                        "Nod: denied by the owner, who says: {reason}\nDo not try the same {what} again. Change it as they say, or ask them."
                    ),
                    None => "Nod: denied by the owner. Do not try again without asking them.".into(),
                })
            }
            End::TimedOut { waiting } => {
                self.batches.set_late(self.object, waiting, crate::now());
                self.log(Record { outcome: Some(Outcome::TimedOut), ..record });
                let next = if waiting {
                    format!(
                        "It is still waiting on the owner's phone. Once they approve it,\nrun the same {what} again."
                    )
                } else {
                    format!(
                        "Ask the owner to be at this PC or to have their phone online, then run the same {what} again."
                    )
                };
                Err(format!("Nod: nobody approved this {what} in time. {nothing}\n{next}"))
            }
            End::Stopped => Err(format!("Nod: stopped. {nothing}")),
            End::Nobody(reason) => {
                self.log(Record { outcome: Some(Outcome::Failed), reason: Some(reason.clone()), ..record });
                Err(format!(
                    "Nod: nobody could be asked. {nothing}\n{reason}.\nThe owner can check Nod with: {}",
                    self.host.setup_command()
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<OsString> {
        text.split(' ').map(OsString::from).collect()
    }

    #[test]
    fn a_program_in_the_repository_is_never_taken_for_ssh_keygen() {
        let found = on_path(OsStr::new(r"C:\Git\usr\bin;;.;tools;C:\OpenSSH;"));
        assert_eq!(found, [r"C:\Git\usr\bin\ssh-keygen.exe", r"C:\OpenSSH\ssh-keygen.exe"].map(PathBuf::from));
    }

    #[test]
    fn a_reason_is_one_line_that_shows_everything_in_it() {
        assert_eq!(one_line(" Split it\n in two\u{202e} ").as_deref(), Some("Split it in two[U+202E]"));
        assert_eq!(one_line(" \n "), None);
        assert_eq!(one_line(&"a".repeat(999)).unwrap().len(), REASON_MAX);
    }

    #[test]
    fn only_a_request_to_sign_for_git_is_for_nod() {
        let sign = parse_args(&args("-Y sign -n git -f C:/k.pub C:/tmp/buffer")).unwrap();
        assert_eq!(sign, SignRequest { key_file: "C:/k.pub".into(), buffer: "C:/tmp/buffer".into() });
        assert!(parse_args(&args("-Y sign -n git -f k.pub -U buffer")).is_some());
        for other in [
            "-Y verify -n git -f allowed -I me -s sig",
            "-Y find-principals -f allowed -s sig",
            "-Y check-novalidate -n git -s sig",
            "-Y sign -n file -f k.pub buffer",
            "-Y sign -n git -f k.pub",
            "-Y sign -n git -f k.pub a b",
            "-Y sign -n git -f k.pub -O hashalg=sha256 buffer",
            "-l -f k.pub",
            "-Y",
        ] {
            assert_eq!(parse_args(&args(other)), None, "{other}");
        }
    }
}
