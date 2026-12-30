// Catches slips. Someone who means to hide a secret still can.
use crate::diff::{patch, read_hunk};
use nod_protocol::object::Object;
use std::path::Path;
use std::time::Duration;

const LIMIT: Duration = Duration::from_millis(1500);
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const NAMES: &[&str] = &[
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    ".netrc",
    "_netrc",
    ".pypirc",
    ".git-credentials",
    ".htpasswd",
    "credentials.json",
    "service-account.json",
    "serviceaccountkey.json",
    "keystore.properties",
];
const ENDS: &[&str] = &[".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".ppk"];
// Android's tools give everyone the same one.
const SHARED: &str = "debug.keystore";
const EXAMPLES: &[&str] = &["example", "sample", "template", "dist", "defaults"];
// How the keys of well-known services start, and how many letters follow at least.
const TOKENS: &[(&str, usize)] = &[
    ("ghp_", 36),
    ("gho_", 36),
    ("ghu_", 36),
    ("ghs_", 36),
    ("ghr_", 36),
    ("github_pat_", 60),
    ("glpat-", 20),
    ("npm_", 36),
    ("sk-ant-", 40),
    ("sk-proj-", 40),
    ("sk_live_", 20),
    ("rk_live_", 20),
    ("xoxb-", 20),
    ("xoxp-", 20),
    ("AIza", 35),
    ("AKIA", 16),
];
// A made-up key in a test or a guide repeats itself more than a real one.
const VARIED: usize = 8;
const KEY_LETTERS: usize = 40;
// Between the first line of a private key and its letters there may be a few about how it is locked.
const KEY_NEAR: u32 = 5;

pub(crate) fn is_workflow(path: &str) -> bool {
    path.starts_with(".github/workflows/") || path.starts_with(".github/actions/")
}

pub(crate) fn is_secret_by_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let environment = name.starts_with(".env.") || name.ends_with(".env");
    if environment {
        return !name.split(['.', '-', '_']).any(|part| EXAMPLES.contains(&part));
    }
    name != SHARED && (NAMES.contains(&name.as_str()) || ENDS.iter().any(|end| name.ends_with(end)))
}

fn holds_a_token(line: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    TOKENS.iter().any(|(start, least)| {
        line.match_indices(start).any(|(at, _)| {
            let rest = &line[at + start.len()..];
            let token = &rest[..rest.find(|c| !word(c)).unwrap_or(rest.len())];
            let mut letters: Vec<u8> = token.bytes().collect();
            letters.sort_unstable();
            letters.dedup();
            token.len() >= *least
                && letters.len() >= VARIED
                && !line[..at].ends_with(word)
                && !token.to_ascii_lowercase().contains("example")
        })
    })
}

fn holds_key_letters(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='))
        .any(|run| run.len() >= KEY_LETTERS)
}

// What follows the first line of a private key, if this is one.
fn after_key_header(line: &str) -> Option<&str> {
    let (kind, rest) = line.split_once("-----BEGIN ")?.1.split_once("-----")?;
    kind.contains("PRIVATE KEY").then_some(rest)
}

fn secrets_in(patch: &[u8]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut before, mut after, mut near) = (0usize, 0usize, 0u32);
    let mut file = String::new();
    for raw in patch.split(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(raw);
        if before == 0 && after == 0 {
            if let Some((old, new, _)) = read_hunk(&text) {
                (before, after) = (old, new);
            } else if let Some(path) = text.strip_prefix("+++ ") {
                file = path.trim_end_matches('\t').to_string();
                near = 0;
            }
            continue;
        }
        let Some(line) = text.strip_prefix('+') else {
            before = before.saturating_sub(usize::from(text.starts_with('-')));
            continue;
        };
        after = after.saturating_sub(1);
        let mut secret = holds_a_token(line);
        if let Some(rest) = after_key_header(line) {
            near = KEY_NEAR;
            secret |= holds_key_letters(rest);
        } else if near > 0 {
            near -= 1;
            secret |= holds_key_letters(line);
        }
        if secret && found.last() != Some(&file) {
            found.push(file.clone());
        }
    }
    found
}

// The files whose new lines look like they hold a key.
pub(crate) fn secrets(cwd: &Path, object: &Object) -> Vec<String> {
    patch(cwd, object, "-U0", LIMIT, MAX_BYTES).map(|(bytes, _)| secrets_in(&bytes)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Put together here, so that this file does not look like it holds one.
    fn token(start: &str, length: usize) -> String {
        let letters = "a8Kq2ZxW7mPd4RtY9sLfGh3VbNc6JuE1oTi5Cv";
        format!("{start}{}", letters.chars().cycle().take(length).collect::<String>())
    }

    fn header(kind: &str) -> String {
        format!("-----BEGIN {kind}PRIVATE KEY-----")
    }

    #[test]
    fn files_that_usually_hold_a_secret_are_known_by_name() {
        for path in
            [".env", "app/.env.local", ".env.production", "prod.env", "keys/ID_RSA", "a/release.jks", "x.p12", ".netrc"]
        {
            assert!(is_secret_by_name(path), "{path}");
        }
        for path in [
            ".env.example",
            ".env.local.sample",
            "example.env",
            ".environment",
            "src/env.rs",
            "id_rsa.pub",
            "android/debug.keystore",
            "keystore.rs",
            "cert.pem",
        ] {
            assert!(!is_secret_by_name(path), "{path}");
        }
    }

    #[test]
    fn only_what_github_runs_is_a_workflow() {
        assert!(is_workflow(".github/workflows/release.yml") && is_workflow(".github/actions/setup/action.yml"));
        assert!(!is_workflow(".github/dependabot.yml") && !is_workflow("docs/.github/workflows/a.yml"));
    }

    #[test]
    fn keys_of_known_services_are_found_and_made_up_ones_are_not() {
        for (start, least) in TOKENS {
            assert!(holds_a_token(&format!("const KEY = \"{}\";", token(start, *least))), "{start}");
            assert!(!holds_a_token(&token(start, least - 1)), "{start}, too short");
            assert!(!holds_a_token(&format!("{start}{}", "x".repeat(*least))), "{start}, made up");
        }
        assert!(!holds_a_token(&format!("my{}", token("npm_", 36))), "part of a longer word");
        assert!(!holds_a_token(&format!("AKIA{}", "IOSFODNN7EXAMPLE")));
    }

    #[test]
    fn a_private_key_is_told_from_code_that_mentions_one() {
        let (letters, head) = (token("MII", 61), header("RSA "));
        let patch = |lines: &[&str]| {
            let lines: String = lines.iter().map(|line| format!("+{line}\n")).collect();
            format!(
                "diff --git a.txt a.txt\n--- /dev/null\n+++ a.txt\n@@ -0,0 +1,{} @@\n{lines}",
                lines.lines().count()
            )
        };
        let found = |lines: &[&str]| !secrets_in(patch(lines).as_bytes()).is_empty();
        assert!(found(&[&head, &letters]));
        assert!(found(&[&head, "Proc-Type: 4,ENCRYPTED", "DEK-Info: AES-256-CBC,00", "", &letters]));
        assert!(found(&[&format!("key = \"{head}\\n{letters}\"")]));
        assert!(!found(&[&format!("if text.starts_with(\"{head}\") {{"), "    return Kind::Private;"]));
        assert!(!found(&[&letters]), "letters alone may be anything");
        assert!(!found(&["-----BEGIN CERTIFICATE-----", &letters]));
    }

    #[test]
    fn only_added_lines_count_and_each_file_is_named_once() {
        let key = token("ghp_", 36);
        let patch = format!(
            "diff --git a b.txt a b.txt\n--- a b.txt\t\n+++ a b.txt\t\n@@ -1 +1,2 @@\n-old\n+{key}\n+{key}\n\
             diff --git c.txt c.txt\n--- c.txt\n+++ c.txt\n@@ -3,2 +2,0 @@ fn x\n-{key}\n-more\n\
             diff --git d.txt d.txt\n--- d.txt\n+++ d.txt\n@@ -1 +1 @@\n-one\n+++ {key}\n"
        );
        assert_eq!(secrets_in(patch.as_bytes()), ["a b.txt", "d.txt"]);
    }
}
