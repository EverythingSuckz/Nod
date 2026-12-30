// A program of its own: a line for the request, one for each change, and one line back.
use crate::quiet;
use anyhow::{Context, Result};
use nod_protocol::chain::Offer;
use nod_protocol::messages::Facts;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::time::{Duration, Instant};

const CLOSE_LIMIT: Duration = Duration::from_millis(700);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptRequest {
    // The whole commit or tag. The prompt reads it itself, shows what it finds and signs that.
    pub object: String,
    pub facts: Facts,
    pub pc: String,
    pub limit_secs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<Offer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhoneState {
    Ringing,
    Seen,
    Unreached,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub phones: Vec<(String, PhoneState)>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "lowercase")]
pub enum PromptAnswer {
    Signed {
        signature: String,
    },
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Unavailable {
        reason: String,
    },
}

pub trait LocalPrompter: Send + Sync {
    fn open(
        &self,
        request: &PromptRequest,
        answer: Box<dyn FnOnce(PromptAnswer) + Send>,
    ) -> Result<Box<dyn OpenPrompt>>;
}

pub trait OpenPrompt: Send {
    fn update(&mut self, status: &Status);
    fn close(&mut self);
}

pub struct ExePrompter {
    pub exe: PathBuf,
}

struct Running {
    child: Child,
    input: Option<ChildStdin>,
}

fn line(value: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(value).expect("plain data");
    line.push(b'\n');
    line
}

impl LocalPrompter for ExePrompter {
    fn open(
        &self,
        request: &PromptRequest,
        answer: Box<dyn FnOnce(PromptAnswer) + Send>,
    ) -> Result<Box<dyn OpenPrompt>> {
        let mut child = quiet(&self.exe)
            .arg("prompt")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("starting {}", self.exe.display()))?;
        let mut input = child.stdin.take().context("the prompt has no input")?;
        let output = child.stdout.take().context("the prompt has no output")?;
        let _ = input.write_all(&line(request)).and_then(|()| input.flush());
        std::thread::spawn(move || {
            let said = BufReader::new(output)
                .lines()
                .map_while(|line| line.ok())
                .find_map(|line| serde_json::from_str(&line).ok());
            answer(said.unwrap_or(PromptAnswer::Unavailable { reason: "the prompt closed by itself".into() }));
        });
        Ok(Box::new(Running { child, input: Some(input) }))
    }
}

impl OpenPrompt for Running {
    fn update(&mut self, status: &Status) {
        if let Some(input) = &mut self.input {
            if input.write_all(&line(status)).and_then(|()| input.flush()).is_err() {
                self.input = None;
            }
        }
    }

    fn close(&mut self) {
        self.input = None;
        let started = Instant::now();
        while started.elapsed() < CLOSE_LIMIT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_on_the_wire_stay_the_same() {
        let signed = PromptAnswer::Signed { signature: "AA".into() };
        assert_eq!(serde_json::to_string(&signed).unwrap(), r#"{"answer":"signed","signature":"AA"}"#);
        assert_eq!(serde_json::to_string(&PromptAnswer::Deny { reason: None }).unwrap(), r#"{"answer":"deny"}"#);
        let deny = PromptAnswer::Deny { reason: Some("Wrong branch".into()) };
        assert_eq!(serde_json::to_string(&deny).unwrap(), r#"{"answer":"deny","reason":"Wrong branch"}"#);
        assert_eq!(
            serde_json::from_str::<PromptAnswer>(r#"{"answer":"deny"}"#).unwrap(),
            PromptAnswer::Deny { reason: None }
        );
        let status = Status { phones: vec![("P".into(), PhoneState::Seen)], note: None };
        assert_eq!(serde_json::from_slice::<Status>(&line(&status)).unwrap(), status);
    }

    #[test]
    fn a_program_that_cannot_be_started_is_an_error_that_names_it() {
        let prompter = ExePrompter { exe: "C:/no/such/nod.exe".into() };
        let request = PromptRequest {
            object: String::new(),
            facts: Facts::default(),
            pc: "PC".into(),
            limit_secs: 30,
            offer: None,
            status: None,
        };
        let error = prompter.open(&request, Box::new(|_| {})).err().unwrap();
        assert!(format!("{error:#}").contains("nod.exe"));
    }
}
