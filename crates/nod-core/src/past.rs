use crate::context::{changes, git_read, Changes};
use crate::diff::{diff, Diff};
use nod_protocol::object::{self, Object};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(5);
const MAX_BYTES: u64 = 1024 * 1024;

// A commit from the log, as git still has it.
#[derive(Clone, Debug)]
pub struct Past {
    folder: PathBuf,
    pub object: Object,
    pub changed: (u32, u32, u32),
    pub files: Vec<String>,
    pub lines: Vec<(u32, u32)>,
}

impl Past {
    // An id names one commit only, so a folder that does not have it is simply not the right one.
    pub fn read(folders: &[PathBuf], id: &str) -> Option<Self> {
        let is_id = matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit());
        folders.iter().filter(|_| is_id).find_map(|folder| Self::read_in(folder, id))
    }

    fn read_in(folder: &Path, id: &str) -> Option<Self> {
        let (stored, cut) = git_read(folder, &["cat-file", "commit", id], LIMIT, MAX_BYTES)?;
        let object = object::parse(&object::unsigned(&stored).0).ok().filter(|_| !cut)?;
        let Changes { files, lines, changed, .. } = changes(folder, &object)?;
        Some(Self { folder: folder.to_path_buf(), object, changed, files, lines })
    }

    pub fn diff(&self) -> Option<Diff> {
        diff(&self.folder, &self.object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Repo;

    #[test]
    fn a_commit_is_found_again_in_whichever_folder_has_it() {
        let (other, repo) = (Repo::new(), Repo::new());
        repo.write("a.txt", "one\n");
        repo.commit("First");
        repo.write("a.txt", "one\ntwo\n");
        repo.write("b.txt", "new\n");
        repo.commit("Second\n\nAnd why.");
        let id = repo.git(&["rev-parse", "HEAD"]);
        let folders = [other.path().join("gone"), other.path(), repo.path()];

        let past = Past::read(&folders, &id).unwrap();
        assert_eq!((past.object.subject(), past.object.body()), ("Second", "And why."));
        assert_eq!((past.changed, past.files.len()), ((2, 2, 0), 2));
        assert!(past.diff().unwrap().lines.iter().any(|(_, text)| text == "two"));

        assert!(Past::read(&folders[..2], &id).is_none());
        assert!(Past::read(&folders, "HEAD").is_none() && Past::read(&folders, "--all").is_none());
    }
}
