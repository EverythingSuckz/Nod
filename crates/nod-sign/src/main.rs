// Run by git. What is not signing with one of Nod's keys goes on to ssh-keygen.
use anyhow::{Context, Result};
use nod_core::paths::Paths;
use nod_core::prompt::{ExePrompter, LocalPrompter};
use nod_core::settings::AWAY_SECS;
use nod_core::sign::{is_ours, parse_args, real_ssh_keygen, sign, Host, SignRequest};
use nod_core::store::SecretStore;
use nod_windows::cred::CredentialManagerStore;
use nod_windows::{pc_name, presence, procs};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Windows {
    prompter: ExePrompter,
    git_ended: Arc<AtomicBool>,
}

impl Host for Windows {
    fn store(&self) -> &dyn SecretStore {
        &CredentialManagerStore
    }
    fn prompter(&self) -> &dyn LocalPrompter {
        &self.prompter
    }
    fn is_away(&self) -> bool {
        presence::is_away(AWAY_SECS)
    }
    fn programs(&self) -> Vec<String> {
        procs::ancestor_names()
    }
    fn pc_name(&self) -> String {
        pc_name()
    }
    fn setup_command(&self) -> String {
        format!("\"{}\"", self.prompter.exe.display())
    }
    fn stop(&self) -> Option<&AtomicBool> {
        Some(&self.git_ended)
    }
}

fn sign_for_git(paths: &Paths, myself: &Path, request: &SignRequest) -> Result<i32> {
    let git_ended = procs::parent_ended();
    let raw = std::fs::read(&request.buffer).with_context(|| format!("reading {}", request.buffer.display()))?;
    let host = Windows { prompter: ExePrompter { exe: myself.with_file_name("nod.exe") }, git_ended };
    match sign(&host, paths, &std::env::current_dir()?, &raw) {
        Ok(armored) => {
            let mut path = OsString::from(&request.buffer);
            path.push(".sig");
            std::fs::write(&path, armored).with_context(|| format!("writing {}", PathBuf::from(&path).display()))?;
            Ok(0)
        }
        Err(said) => {
            // Git may be gone, and then nobody listens.
            let _ = writeln!(std::io::stderr(), "{said}");
            Ok(1)
        }
    }
}

fn run() -> Result<i32> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let paths = Paths::from_env()?;
    let myself = std::env::current_exe()?;
    if let Some(request) = parse_args(&args) {
        if is_ours(&paths, &request.key_file)? {
            return sign_for_git(&paths, &myself, &request);
        }
    }
    let real = real_ssh_keygen(&paths, &myself).context("ssh-keygen was not found; it comes with Git for Windows")?;
    let status = Command::new(&real).args(&args).status().with_context(|| format!("starting {}", real.display()))?;
    Ok(status.code().unwrap_or(1))
}

fn main() {
    nod_windows::leave_out_current_folder();
    std::process::exit(run().unwrap_or_else(|e| {
        eprintln!("Nod: {e:#}");
        1
    }));
}
