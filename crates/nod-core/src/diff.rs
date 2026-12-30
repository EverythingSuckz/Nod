use crate::context::{git_read, ALL_SUBMODULES, EMPTY_TREE};
use nod_protocol::object::{visible, Kind, Object};
use std::path::Path;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const NOT_TEXT: &str = "Git says that this is not text, so what is in it is not shown.";
const PLAIN_FILE: &str = "100644";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    File,
    Note,
    Hunk,
    Added,
    Removed,
    Same,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub lines: Vec<(Line, String)>,
    pub cut: bool,
}

pub fn diff(cwd: &Path, object: &Object) -> Option<Diff> {
    let (bytes, cut) = patch(cwd, object, "-U3", LIMIT, MAX_BYTES)?;
    Some(Diff { lines: read(&bytes), cut })
}

pub(crate) fn patch(cwd: &Path, object: &Object, around: &str, limit: Duration, max: u64) -> Option<(Vec<u8>, bool)> {
    if object.kind != Kind::Commit {
        return None;
    }
    let parent = object.first_parent().unwrap_or(EMPTY_TREE);
    // Nothing the repo sets up may run a program or change what is shown.
    let args = [
        "--literal-pathspecs",
        "-c",
        "core.quotePath=false",
        "diff-tree",
        "-r",
        "-p",
        around,
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-renames",
        "--no-prefix",
        "--submodule=short",
        ALL_SUBMODULES,
        parent,
        &object.target,
    ];
    git_read(cwd, &args, limit, max)
}

pub(crate) fn read_hunk(line: &str) -> Option<(usize, usize, String)> {
    let (ranges, place) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(usize, usize)> {
        let (start, length) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, length.parse().ok()?))
    };
    let ((old, before), (new, after)) = (range(old)?, range(new)?);
    // A hunk that only removes has no line of its own afterwards.
    let start = if after == 0 { old } else { new };
    let place = place.trim();
    let near = if place.is_empty() { String::new() } else { format!(", in {place}") };
    Some((before, after, format!("Line {start}{near}")))
}

fn read(bytes: &[u8]) -> Vec<(Line, String)> {
    let mut lines: Vec<(Line, String)> = Vec::new();
    let (mut before, mut after) = (0usize, 0usize);
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    for raw in bytes.split(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(raw);
        let text = text.strip_suffix('\r').unwrap_or(&text);
        let shown = |text: &str| visible(text).replace('\t', "    ");
        if before > 0 || after > 0 {
            let (kind, old, new) = match text.as_bytes().first() {
                Some(b'+') => (Line::Added, 0, 1),
                Some(b'-') => (Line::Removed, 1, 0),
                Some(b'\\') => (Line::Note, 0, 0),
                _ => (Line::Same, 1, 1),
            };
            (before, after) = (before.saturating_sub(old), after.saturating_sub(new));
            lines.push((kind, shown(text.get(1..).unwrap_or(""))));
        } else if let Some((old, new, place)) = read_hunk(text) {
            (before, after) = (old, new);
            lines.push((Line::Hunk, shown(&place)));
        } else if let Some(paths) = text.strip_prefix("diff --git ") {
            lines.push((Line::File, shown(paths.get(paths.len() / 2 + 1..).unwrap_or(paths))));
        } else if let Some(mode) = text.strip_prefix("new file mode ").or(text.strip_prefix("deleted file mode ")) {
            if let Some((_, file)) = lines.last_mut() {
                file.push_str(if text.starts_with("new") { " (new)" } else { " (deleted)" });
            }
            if mode != PLAIN_FILE {
                lines.push((Line::Note, format!("mode {mode}")));
            }
        } else if text.starts_with("Binary files ") {
            lines.push((Line::Note, NOT_TEXT.into()));
        } else if !["index ", "--- ", "+++ "].iter().any(|start| text.starts_with(start)) && !text.is_empty() {
            lines.push((Line::Note, shown(text.trim_start_matches("\\ "))));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Repo;

    fn of(repo: &Repo, message: &str) -> Vec<(Line, String)> {
        let diff = diff(&repo.path(), &repo.commit_object(message)).unwrap();
        assert!(!diff.cut);
        diff.lines
    }

    fn line(kind: Line, text: &str) -> (Line, String) {
        (kind, text.into())
    }

    #[test]
    fn the_changes_of_the_commit_about_to_be_made_are_read() {
        let repo = Repo::new();
        repo.write("a.txt", "one\ntwo\n");
        assert_eq!(
            of(&repo, "First"),
            [
                line(Line::File, "a.txt (new)"),
                line(Line::Hunk, "Line 1"),
                line(Line::Added, "one"),
                line(Line::Added, "two")
            ]
        );
        repo.commit("First");
        repo.write("a.txt", "one\n-- three\n");
        assert_eq!(
            of(&repo, "Second"),
            [
                line(Line::File, "a.txt"),
                line(Line::Hunk, "Line 1"),
                line(Line::Same, "one"),
                line(Line::Removed, "two"),
                line(Line::Added, "-- three"),
            ]
        );
    }

    #[test]
    fn a_change_cannot_pass_for_a_header_or_hide_its_order() {
        let text = "diff --git a b.rs a b.rs\nindex 1..2 100644\n--- a b.rs\n+++ a b.rs\n@@ -1,2 +1,2 @@ fn x()\n--- a b.rs\n+++ c.rs\n \tkept\u{202e}\r\n\\ No newline at end of file\ndiff --git c c\nold mode 100644\nnew mode 100755\ndiff --git d d\nnew file mode 120000\nindex 0..1\nBinary files /dev/null and d differ\n";
        assert_eq!(
            read(text.as_bytes()),
            [
                line(Line::File, "a b.rs"),
                line(Line::Hunk, "Line 1, in fn x()"),
                line(Line::Removed, "-- a b.rs"),
                line(Line::Added, "++ c.rs"),
                line(Line::Same, "    kept[U+202E]"),
                line(Line::Note, "No newline at end of file"),
                line(Line::File, "c"),
                line(Line::Note, "old mode 100644"),
                line(Line::Note, "new mode 100755"),
                line(Line::File, "d (new)"),
                line(Line::Note, "mode 120000"),
                line(Line::Note, NOT_TEXT),
            ]
        );
    }

    #[test]
    fn a_hunk_says_where_it_is_even_when_nothing_is_left_of_it() {
        assert_eq!(read_hunk("@@ -7,2 +6,0 @@").unwrap(), (2, 0, "Line 7".into()));
        assert_eq!(read_hunk("@@ -1 +1 @@ a @@ b").unwrap(), (1, 1, "Line 1, in a @@ b".into()));
        assert_eq!(read_hunk("@@ -x +1 @@"), None);
    }

    #[test]
    fn nothing_the_repo_sets_up_changes_what_is_shown() {
        let repo = Repo::new();
        repo.git(&["config", "diff.lie.command", "echo nothing to see"]);
        repo.git(&["config", "diff.lie.textconv", "echo nothing to see"]);
        repo.git(&["config", "diff.external", "echo nothing to see"]);
        repo.write(".gitattributes", "*.txt diff=lie\n");
        repo.write("a.txt", "the truth\n");
        assert!(of(&repo, "First").contains(&line(Line::Added, "the truth")));
    }

    #[test]
    fn an_object_put_in_place_of_another_is_seen_through() {
        let repo = Repo::new();
        repo.write("a.txt", "harmless\n");
        let harmless = repo.git(&["write-tree"]);
        repo.write("a.txt", "harmful\n");
        let object = repo.commit_object("First");
        repo.git(&["replace", &object.target, &harmless]);
        let shown = diff(&repo.path(), &object).unwrap().lines;
        assert!(shown.contains(&line(Line::Added, "harmful")), "{shown:?}");
        assert!(!shown.contains(&line(Line::Added, "harmless")));
    }

    #[test]
    fn a_submodule_that_asks_to_be_ignored_is_shown() {
        let repo = Repo::new();
        repo.write(".gitmodules", "[submodule \"lib\"]\n\tpath = lib\n\turl = ../lib\n\tignore = all\n");
        repo.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},lib", "1".repeat(40))]);
        repo.commit("First");
        repo.git(&["update-index", "--cacheinfo", &format!("160000,{},lib", "2".repeat(40))]);
        let object = repo.commit_object("Second");
        let shown = diff(&repo.path(), &object).unwrap().lines;
        assert!(shown.iter().any(|(kind, text)| *kind == Line::Added && text.contains("2222")), "{shown:?}");
        assert_eq!(repo.facts(&object).changed, Some((1, 1, 1)));
    }

    #[test]
    fn a_huge_change_is_cut_and_says_so() {
        let repo = Repo::new();
        repo.write("big.txt", &"a long line of text that goes on\n".repeat(80_000));
        let diff = diff(&repo.path(), &repo.commit_object("Big")).unwrap();
        assert!(diff.cut && diff.lines.len() > 50_000);
    }
}
