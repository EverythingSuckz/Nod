use crate::quiet;
use crate::risk;
use nod_protocol::messages::{Facts, Flagged};
use nod_protocol::object::{Kind, Object};
use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const NOT_REQUESTERS: &[&str] = &[
    "nod-sign.exe",
    "git.exe",
    "sh.exe",
    "bash.exe",
    "env.exe",
    "timeout.exe",
    "nohup.exe",
    "xargs.exe",
    "winpty.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "openconsole.exe",
];
pub(crate) const ALL_SUBMODULES: &str = "--ignore-submodules=none";
pub(crate) const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const GIT_LIMIT: Duration = Duration::from_millis(1500);
const OUTPUT_MAX: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub root: PathBuf,
    pub git_dir: PathBuf,
}

pub fn find_repo(start: &Path) -> Option<Place> {
    for dir in start.ancestors() {
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return Some(Place { root: dir.to_path_buf(), git_dir: dot_git });
        }
        if dot_git.is_file() {
            let text = std::fs::read_to_string(&dot_git).ok()?;
            let target = Path::new(text.trim().strip_prefix("gitdir:")?.trim());
            let git_dir = if target.is_absolute() { target.to_path_buf() } else { dir.join(target) };
            return Some(Place { root: dir.to_path_buf(), git_dir });
        }
    }
    None
}

pub fn branch_from_head(git_dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(reference) = head.strip_prefix("ref: ") {
        return Some(reference.strip_prefix("refs/heads/").unwrap_or(reference).to_string());
    }
    (head.len() >= 7 && head.is_ascii()).then(|| format!("detached at {}", &head[..7]))
}

fn friendly(program: &str) -> String {
    let base = program.strip_suffix(".exe").or(program.strip_suffix(".EXE")).unwrap_or(program);
    match base.to_ascii_lowercase().as_str() {
        "claude" => "Claude Code".into(),
        "code" => "VS Code".into(),
        "cursor" => "Cursor".into(),
        "codex" => "Codex".into(),
        "githubdesktop" => "GitHub Desktop".into(),
        "windowsterminal" => "Windows Terminal".into(),
        "explorer" => "A program".into(),
        _ => base.to_string(),
    }
}

pub fn requester(programs: &[String]) -> Option<String> {
    programs
        .iter()
        .find(|name| !NOT_REQUESTERS.contains(&name.to_ascii_lowercase().as_str()))
        .map(|name| friendly(name))
}

fn git_output(cwd: &Path, args: &[&str]) -> Option<Vec<u8>> {
    git_read(cwd, args, GIT_LIMIT, OUTPUT_MAX).filter(|(_, cut)| !cut).map(|(bytes, _)| bytes)
}

pub(crate) fn git_read(cwd: &Path, args: &[&str], limit: Duration, max: u64) -> Option<(Vec<u8>, bool)> {
    git_fed(cwd, args, Vec::new(), limit, max)
}

pub(crate) fn git_fed(cwd: &Path, args: &[&str], input: Vec<u8>, limit: Duration, max: u64) -> Option<(Vec<u8>, bool)> {
    let mut child = quiet("git")
        // `git replace` can show one object in the place of another, but what is signed is the real one.
        .arg("--no-replace-objects")
        .args(args)
        .current_dir(cwd)
        .stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || stdin.write_all(&input));
    }
    let stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take(max + 1).read_to_end(&mut bytes);
        let _ = sender.send(read.map(|_| bytes));
    });
    let started = Instant::now();
    let read = receiver.recv_timeout(limit).ok().and_then(|read| read.ok());
    let cut = read.as_ref().is_some_and(|bytes| bytes.len() as u64 > max);
    let left = limit.saturating_sub(started.elapsed());
    let whole = !cut && wait(&mut child, left);
    if !whole {
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut bytes = read.filter(|_| whole || cut)?;
    bytes.truncate(max as usize);
    Some((bytes, cut))
}

fn wait(child: &mut std::process::Child, limit: Duration) -> bool {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(5)),
            _ => return false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub files: Vec<String>,
    pub lines: Vec<(u32, u32)>,
    pub changed: (u32, u32, u32),
    deleted: HashSet<String>,
}

// First a line and a path for each file, saying what was done to it, then the counts.
fn read_changes(bytes: &[u8]) -> Changes {
    let mut changes = Changes::default();
    let mut items = bytes.split(|b| *b == 0).filter(|item| !item.is_empty());
    while let Some(item) = items.next() {
        let text = String::from_utf8_lossy(item);
        if text.starts_with(':') {
            let path = items.next().map(String::from_utf8_lossy).unwrap_or_default();
            if text.ends_with('D') {
                changes.deleted.insert(path.into_owned());
            }
            continue;
        }
        let mut parts = text.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let number = |text: &str| text.trim().parse::<u32>().unwrap_or(0);
        let (added, removed) = (number(added), number(removed));
        changes.changed.0 = changes.changed.0.saturating_add(1);
        changes.changed.1 = changes.changed.1.saturating_add(added);
        changes.changed.2 = changes.changed.2.saturating_add(removed);
        changes.lines.push((added, removed));
        changes.files.push(path.to_string());
    }
    changes
}

pub(crate) fn changes(cwd: &Path, object: &Object) -> Option<Changes> {
    if object.kind != Kind::Commit {
        return None;
    }
    let parent = object.first_parent().unwrap_or(EMPTY_TREE);
    let args = [
        "--literal-pathspecs",
        "diff-tree",
        "-r",
        "--raw",
        "--numstat",
        "-z",
        "--no-renames",
        ALL_SUBMODULES,
        parent,
        &object.target,
    ];
    git_output(cwd, &args).map(|bytes| read_changes(&bytes))
}

// A commit that cannot be read says nothing either way.
fn parent_unsigned(cwd: &Path, object: &Object) -> bool {
    let Some(parent) = object.first_parent().filter(|_| object.kind == Kind::Commit) else { return false };
    let Some(bytes) = git_output(cwd, &["cat-file", "commit", parent]) else { return false };
    let end = bytes.windows(2).position(|pair| pair == b"\n\n").unwrap_or(bytes.len());
    !bytes[..end].split(|b| *b == b'\n').any(|line| line.starts_with(b"gpgsig"))
}

pub fn facts(cwd: &Path, place: Option<&Place>, object: &Object, programs: &[String]) -> Facts {
    let (changes, inside, parent_unsigned) = std::thread::scope(|scope| {
        let changes = scope.spawn(|| changes(cwd, object));
        let inside = scope.spawn(|| risk::secrets(cwd, object));
        let parent_unsigned = parent_unsigned(cwd, object);
        (changes.join().ok().flatten(), inside.join().unwrap_or_default(), parent_unsigned)
    });
    let changed = changes.as_ref().map(|changes| changes.changed);
    let mut changes = changes.unwrap_or_default();
    let (secret, workflow) = flag(&mut changes, &inside);
    let Changes { files, lines, .. } = changes;
    Facts {
        program: requester(programs),
        repo: place.and_then(|place| place.root.file_name()).map(|name| name.to_string_lossy().into_owned()),
        branch: place.and_then(|place| branch_from_head(&place.git_dir)),
        changed,
        files,
        lines,
        parent_unsigned,
        secret,
        workflow,
    }
    .trimmed()
}

// Finds the files worth a warning and names them first, so that a short list has them too.
fn flag(changes: &mut Changes, inside: &[String]) -> (Option<Flagged>, Option<Flagged>) {
    let secret =
        |file: &String| inside.contains(file) || (risk::is_secret_by_name(file) && !changes.deleted.contains(file));
    let kinds: Vec<(bool, bool)> = changes.files.iter().map(|file| (secret(file), risk::is_workflow(file))).collect();
    let mut order: Vec<usize> = (0..kinds.len()).collect();
    order.sort_by_key(|at| match kinds[*at] {
        (true, _) => 0,
        (_, true) => 1,
        _ => 2,
    });
    let of = |wanted: fn(&(bool, bool)) -> bool| {
        let files: Vec<&str> =
            order.iter().filter(|at| wanted(&kinds[**at])).map(|at| changes.files[*at].as_str()).collect();
        Flagged::of(&files)
    };
    // Git writes an unusual name in another way next to the changes than in the list.
    let first_inside = || Flagged::of(&inside.iter().map(String::as_str).collect::<Vec<_>>());
    let flags = (of(|kind| kind.0).or_else(first_inside), of(|kind| kind.1));
    changes.lines = order.iter().map(|at| changes.lines[*at]).collect();
    changes.files = order.iter().map(|at| std::mem::take(&mut changes.files[*at])).collect();
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Repo;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_repo_and_branch_are_found_from_a_folder_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("MyRepo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src").join("deep")).unwrap();
        std::fs::write(repo.join(".git").join("HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        let place = find_repo(&repo.join("src").join("deep")).unwrap();
        assert_eq!(place.root, repo);
        assert_eq!(branch_from_head(&place.git_dir), Some("feature/x".to_string()));
    }

    #[test]
    fn a_worktree_is_followed_and_a_detached_head_named() {
        let dir = tempfile::tempdir().unwrap();
        let git_dir = dir.path().join("main").join(".git").join("worktrees").join("wt");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(git_dir.join("HEAD"), "abcdef1234567890abcdef1234567890abcdef12\n").unwrap();
        let worktree = dir.path().join("wt");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", git_dir.display())).unwrap();
        let place = find_repo(&worktree).unwrap();
        assert_eq!(place.root, worktree);
        assert_eq!(branch_from_head(&place.git_dir), Some("detached at abcdef1".to_string()));
    }

    #[test]
    fn the_requester_is_the_first_program_that_is_not_git_or_a_shell() {
        let chain = names(&["git.exe", "bash.exe", "Git.EXE", "nod-sign.exe", "claude.exe", "explorer.exe"]);
        assert_eq!(requester(&chain).as_deref(), Some("Claude Code"));
        assert_eq!(
            requester(&names(&["git.exe", "timeout.exe", "bash.exe", "claude.exe"])).as_deref(),
            Some("Claude Code")
        );
        assert_eq!(requester(&names(&["git.exe", "zed.exe"])).as_deref(), Some("zed"));
        assert_eq!(requester(&names(&["git.exe", "cmd.exe"])), None);
        assert_eq!(requester(&[]), None);
    }

    #[test]
    fn changed_files_are_counted_with_their_lines() {
        let changes = read_changes(b"30\t2\tsrc/client.ts\0-\t-\tlogo.png\08\t10\ta b\tc.ts\0");
        assert_eq!(changes.changed, (3, 38, 12));
        assert_eq!(changes.files, ["src/client.ts", "logo.png", "a b\tc.ts"]);
        assert_eq!(changes.lines, [(30, 2), (0, 0), (8, 10)]);
        assert_eq!(read_changes(b""), Changes::default());
        assert_eq!(read_changes(b"nonsense\0"), Changes::default());
    }

    #[test]
    fn a_real_commit_is_described_from_the_repo_itself() {
        let repo = Repo::new();
        repo.write("a.txt", "one\ntwo\n");
        let first = repo.commit_object("First");
        let facts = repo.facts(&first);
        assert_eq!(facts.changed, Some((1, 2, 0)));
        assert!(!facts.parent_unsigned, "the first commit has no parent to speak of");

        repo.commit("First");
        repo.write("a.txt", "one\nthree\n");
        repo.write("b.txt", "new\n");
        let second = repo.commit_object("Second");
        let facts = repo.facts(&second);
        assert_eq!(facts.changed, Some((2, 2, 1)));
        assert_eq!(facts.files, ["a.txt", "b.txt"]);
        assert_eq!(facts.lines, [(1, 1), (1, 0)]);
        assert_eq!(facts.branch.as_deref(), Some("main"));
        assert!(facts.parent_unsigned);
        assert_eq!((facts.secret, facts.workflow), (None, None));
    }

    #[test]
    fn risky_files_are_flagged_and_named_first() {
        let repo = Repo::new();
        std::fs::create_dir_all(repo.path().join(".github/workflows")).unwrap();
        repo.write(".env", "A=1\n");
        repo.write("a.txt", "one\n");
        repo.commit("First");

        let key = format!("ghp_{}", "a8Kq2ZxW7mPd4RtY9sLfGh3VbNc6JuE1oTi5");
        repo.git(&["rm", "-q", ".env"]);
        repo.write("a.txt", "one\ntwo\nthree\n");
        repo.write("caf\u{e9} b.txt", &format!("{key}\n"));
        repo.write(".github/workflows/release.yml", "on: push\n");
        repo.write("prod.env", "B=2\n");
        let facts = repo.facts(&repo.commit_object("Second"));
        assert_eq!(facts.secret, Some(Flagged { file: "caf\u{e9} b.txt".into(), count: 2 }));
        assert_eq!(facts.workflow, Some(Flagged { file: ".github/workflows/release.yml".into(), count: 1 }));
        assert_eq!(
            facts.files,
            ["caf\u{e9} b.txt", "prod.env", ".github/workflows/release.yml", ".env", "a.txt"],
            "a deleted .env is good news"
        );
        assert_eq!(facts.lines, [(1, 0), (1, 0), (1, 0), (0, 1), (2, 0)]);
        assert_eq!(facts.changed, Some((5, 5, 1)));
    }
}
